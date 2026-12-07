use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead, BufReader},
    path::Path,
    process::{Command, Output, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::Duration,
};

use crate::board::items::RasterImage;

pub(super) struct PdfInfo {
    pub pages: usize,
    pub outline: BTreeMap<usize, String>,
}

#[derive(Default)]
pub(super) struct RenderProgress {
    rendered: AtomicUsize,
    cancelled: AtomicBool,
}

impl RenderProgress {
    pub(super) fn completed(&self) -> usize {
        self.rendered.load(Ordering::Relaxed)
    }

    pub(super) fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    fn check(&self) -> io::Result<()> {
        if self.cancelled.load(Ordering::Relaxed) {
            Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "Import PDF annulé.",
            ))
        } else {
            Ok(())
        }
    }
}

pub(crate) fn is_pdf(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
}

pub(super) fn inspect(path: &Path) -> io::Result<PdfInfo> {
    if !path.is_file() {
        return Err(io::Error::other("Fichier PDF introuvable."));
    }
    let output = run(Command::new("pdfinfo").arg(path))?;
    let info = String::from_utf8_lossy(&output.stdout);
    let pages = info
        .lines()
        .find_map(|line| line.strip_prefix("Pages:"))
        .and_then(|line| line.trim().parse::<usize>().ok())
        .filter(|&pages| pages != 0)
        .ok_or_else(|| io::Error::other("Nombre de pages du PDF introuvable."))?;

    // Poppler emits the full bookmark tree even when extracting just the first page.
    let xml = run(Command::new("pdftohtml")
        .args(["-xml", "-i", "-stdout", "-f", "1", "-l", "1"])
        .arg(path));
    let outline = xml
        .ok()
        .map(|output| read_outline(&String::from_utf8_lossy(&output.stdout), pages))
        .unwrap_or_default();
    Ok(PdfInfo { pages, outline })
}

fn read_outline(xml: &str, pages: usize) -> BTreeMap<usize, String> {
    // Drop the declaration of Poppler's external DTD without enabling DTD processing.
    let Some((_, body)) = xml.split_once("<pdf2xml") else {
        return BTreeMap::new();
    };
    let xml = format!("<pdf2xml{body}");
    let Ok(document) = roxmltree::Document::parse(&xml) else {
        return BTreeMap::new();
    };
    let Some(outline) = document
        .root_element()
        .children()
        .find(|node| node.has_tag_name("outline"))
    else {
        return BTreeMap::new();
    };

    let mut sections = BTreeMap::new();
    for entry in outline
        .descendants()
        .filter(|node| node.has_tag_name("item"))
    {
        let page = entry
            .attribute("page")
            .and_then(|value| value.parse::<usize>().ok());
        if let Some(page) = page.filter(|page| (1..=pages).contains(page)) {
            let name = entry.text().unwrap_or_default().trim();
            if !name.is_empty() {
                sections.entry(page).or_insert_with(|| name.to_owned());
            }
        }
    }
    sections
}

pub(super) fn render(
    path: &Path,
    pages: usize,
    progress: &RenderProgress,
) -> io::Result<Vec<RasterImage>> {
    let cores = thread::available_parallelism().map_or(1, |cores| cores.get());
    let workers = cores.min(4).min(pages.div_ceil(4)).max(1);
    let images = render_parallel(path, pages, workers, 1800, progress)?;
    RasterImage::preload(&images);
    Ok(images)
}

pub(super) fn thumbnails(
    path: &Path,
    pages: usize,
    progress: &RenderProgress,
) -> io::Result<Vec<RasterImage>> {
    render_parallel(path, pages, 1, 150, progress)
}

fn render_parallel(
    path: &Path,
    pages: usize,
    workers: usize,
    side: u32,
    progress: &RenderProgress,
) -> io::Result<Vec<RasterImage>> {
    let chunk = pages.div_ceil(workers);
    if workers == 1 {
        return render_range(path, 1, pages, pages, side, progress);
    }
    thread::scope(|scope| {
        let workers = (1..=pages)
            .step_by(chunk)
            .map(|first| {
                let last = first.saturating_add(chunk - 1).min(pages);
                thread::Builder::new().spawn_scoped(scope, move || {
                    render_range(path, first, last, pages, side, progress)
                })
            })
            .collect::<io::Result<Vec<_>>>()?;

        let mut images = Vec::with_capacity(pages);
        for worker in workers {
            let range = worker
                .join()
                .map_err(|_| io::Error::other("Rendu du PDF interrompu."))??;
            images.extend(range);
        }
        Ok(images)
    })
}

fn render_range(
    path: &Path,
    first: usize,
    last: usize,
    pages: usize,
    side: u32,
    progress: &RenderProgress,
) -> io::Result<Vec<RasterImage>> {
    let output = tempfile::tempdir()?;
    let mut command = Command::new("pdftoppm");
    command
        .args(["-png", "-cropbox", "-progress", "-scale-to"])
        .arg(side.to_string())
        .arg("-f")
        .arg(first.to_string());
    if last < pages {
        command.arg("-l").arg(last.to_string());
    }
    command.arg(path).arg(output.path().join("page"));
    render_pages(&mut command, first, last, progress)?;

    let mut files = fs::read_dir(output.path())?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    // Each range has its own output directory and Poppler pads its page numbers.
    files.sort_unstable();
    if files.len() != last - first + 1 {
        return Err(io::Error::other(
            "Le PDF a changé ou certaines pages sont illisibles.",
        ));
    }
    files
        .into_iter()
        .map(|path| {
            progress.check()?;
            RasterImage::from_png(fs::read(path)?).map_err(io::Error::other)
        })
        .collect()
}

fn render_pages(
    command: &mut Command,
    first: usize,
    last: usize,
    progress: &RenderProgress,
) -> io::Result<()> {
    progress.check()?;
    let mut child = command
        .env("LC_ALL", "C")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| launch_error("pdftoppm", error))?;
    let stderr = child.stderr.take().expect("sortie d’erreur de pdftoppm");
    thread::scope(|scope| {
        let (send, receive) = mpsc::channel();
        let reader = thread::Builder::new().spawn_scoped(scope, move || {
            for line in BufReader::new(stderr).lines() {
                if send.send(line).is_err() {
                    break;
                }
            }
        });
        if let Err(error) = reader {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        let mut next = first;
        let mut diagnostic = None;
        let reading = loop {
            if let Err(error) = progress.check() {
                break Err(error);
            }
            match receive.recv_timeout(Duration::from_millis(32)) {
                Ok(Ok(line)) => {
                    let mut fields = line.splitn(3, ' ');
                    let page = fields.next().and_then(|field| field.parse::<usize>().ok());
                    let total = fields.next().and_then(|field| field.parse::<usize>().ok());
                    if page == Some(next)
                        && next <= last
                        && total.is_some()
                        && fields.next().is_some()
                    {
                        progress.rendered.fetch_add(1, Ordering::Relaxed);
                        next += 1;
                    } else if diagnostic.is_none() {
                        diagnostic = Some(line);
                    }
                }
                Ok(Err(error)) => break Err(error),
                Err(RecvTimeoutError::Disconnected) => break Ok(()),
                Err(RecvTimeoutError::Timeout) => {}
            }
        };
        if reading.is_err() {
            let _ = child.kill();
        }
        let status = child.wait();
        reading?;
        let status = status?;
        if !status.success() {
            return Err(io::Error::other(format!(
                "pdftoppm : {}",
                diagnostic.unwrap_or_else(|| status.to_string())
            )));
        }
        Ok(())
    })
}

fn run(command: &mut Command) -> io::Result<Output> {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command
        .env("LC_ALL", "C")
        .output()
        .map_err(|error| launch_error(&program, error))?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(io::Error::other(format!("{program} : {}", error.trim())));
    }
    Ok(output)
}

fn launch_error(program: &str, error: io::Error) -> io::Error {
    if error.kind() == io::ErrorKind::NotFound {
        io::Error::other(format!(
            "{program} est introuvable. Installez les outils Poppler (poppler-utils)."
        ))
    } else {
        error
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_nested_bookmarks_with_escaped_titles_and_skips_missing_destinations() {
        let xml = r#"<!DOCTYPE pdf2xml SYSTEM "pdf2xml.dtd">
            <pdf2xml><outline>
              <item page="1">A &amp; B</item>
              <outline><item page="2">Chapitre</item><item page="1">Doublon</item></outline>
              <item page="0">Lien externe</item><item page="99">Destination absente</item>
            </outline></pdf2xml>"#;
        assert_eq!(
            read_outline(xml, 3),
            BTreeMap::from([(1, "A & B".to_owned()), (2, "Chapitre".to_owned())])
        );
    }

    #[test]
    fn inspects_and_renders_a_real_two_page_pdf_when_poppler_is_available() {
        if Command::new("pdftoppm").arg("-v").output().is_err()
            || Command::new("pdfinfo").arg("-v").output().is_err()
            || Command::new("pdftohtml").arg("-v").output().is_err()
        {
            return;
        }
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Document avec espaces.PDF");
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 500] >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 300] >>",
            "<< /Type /Outlines /First 6 0 R /Last 6 0 R /Count 1 >>",
            "<< /Title (Second) /Parent 5 0 R /Dest [4 0 R /Fit] >>",
        ];
        let mut pdf = String::from("%PDF-1.4\n");
        let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
        for (index, object) in objects.iter().enumerate() {
            xref.push_str(&format!("{:010} 00000 n \n", pdf.len()));
            pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
        }
        let start = pdf.len();
        pdf.push_str(&format!(
            "{xref}trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
        ));
        fs::write(&path, pdf).unwrap();

        let info = inspect(&path).unwrap();
        assert_eq!(info.pages, 2);
        assert_eq!(info.outline.get(&2).map(String::as_str), Some("Second"));
        let progress = RenderProgress::default();
        let images = render_parallel(&path, info.pages, 2, 1800, &progress).unwrap();
        assert_eq!(progress.completed(), 2);
        assert!(images[0].pixel_size().y > images[0].pixel_size().x);
        assert!(images[1].pixel_size().x > images[1].pixel_size().y);

        progress.cancel();
        let cancelled = render(&path, info.pages, &progress).err().unwrap();
        assert_eq!(cancelled.kind(), io::ErrorKind::Interrupted);
    }
}
