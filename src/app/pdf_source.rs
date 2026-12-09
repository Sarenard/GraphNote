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

use crate::board::items::{RasterImage, SvgPage};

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

pub(super) struct PdfPage {
    pub svg: SvgPage,
    pub preview: RasterImage,
}

pub(super) fn render(
    path: &Path,
    pages: usize,
    progress: &RenderProgress,
) -> io::Result<Vec<PdfPage>> {
    let cores = thread::available_parallelism().map_or(1, |cores| cores.get());
    let workers = cores.min(4).min(pages.div_ceil(4)).max(1);
    let output = tempfile::tempdir()?;
    let directory = output.path();
    let mut rendered = thread::scope(|scope| {
        let workers = (1..=workers)
            .map(|start| {
                thread::Builder::new().spawn_scoped(scope, move || {
                    (start..=pages)
                        .step_by(workers)
                        .map(|page| {
                            let output = directory.join(format!("page-{page}.svg"));
                            let mut command = Command::new("pdftocairo");
                            command
                                .args(["-svg", "-origpagesizes", "-f"])
                                .arg(page.to_string())
                                .arg("-l")
                                .arg(page.to_string())
                                .arg(path)
                                .arg(&output);
                            run_cancellable(&mut command, progress)?;
                            let (svg, preview) = SvgPage::from_pdf(fs::read_to_string(output)?)?;
                            progress.rendered.fetch_add(1, Ordering::Relaxed);
                            Ok((page, PdfPage { svg, preview }))
                        })
                        .collect::<io::Result<Vec<_>>>()
                })
            })
            .collect::<io::Result<Vec<_>>>()?;
        let mut rendered = Vec::with_capacity(pages);
        for worker in workers {
            rendered.extend(
                worker
                    .join()
                    .map_err(|_| io::Error::other("Rendu du PDF interrompu."))??,
            );
        }
        Ok::<_, io::Error>(rendered)
    })?;
    rendered.sort_unstable_by_key(|(page, _)| *page);
    RasterImage::preload(rendered.iter().map(|(_, page)| &page.preview));
    Ok(rendered.into_iter().map(|(_, page)| page).collect())
}

pub(super) fn thumbnails(
    path: &Path,
    pages: usize,
    progress: &RenderProgress,
) -> io::Result<Vec<RasterImage>> {
    let output = tempfile::tempdir()?;
    run_cancellable(
        Command::new("pdftoppm")
            .args(["-png", "-cropbox", "-scale-to", "150"])
            .arg(path)
            .arg(output.path().join("page")),
        progress,
    )?;

    let mut files = fs::read_dir(output.path())?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    // Poppler pads page numbers so sorting also preserves their numeric order.
    files.sort_unstable();
    if files.len() != pages {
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

fn run_cancellable(command: &mut Command, progress: &RenderProgress) -> io::Result<()> {
    progress.check()?;
    let program = command.get_program().to_string_lossy().into_owned();
    let mut child = command
        .env("LC_ALL", "C")
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| launch_error(&program, error))?;
    let stderr = child.stderr.take().expect("sortie d’erreur de Poppler");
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
        let mut diagnostic = None;
        let reading = loop {
            if let Err(error) = progress.check() {
                break Err(error);
            }
            match receive.recv_timeout(Duration::from_millis(32)) {
                Ok(Ok(line)) => {
                    if diagnostic.is_none() {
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
                "{program} : {}",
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
        if Command::new("pdftocairo").arg("-v").output().is_err()
            || Command::new("pdfinfo").arg("-v").output().is_err()
            || Command::new("pdftohtml").arg("-v").output().is_err()
        {
            return;
        }
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("Document avec espaces.PDF");
        let text = "BT /F1 24 Tf 30 55 Td (NotesGraph) Tj ET\n";
        let stream = format!("<< /Length {} >>\nstream\n{text}endstream", text.len());
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 500] /Contents 8 0 R /Resources << /Font << /F1 7 0 R >> >> >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 500 300] >>",
            "<< /Type /Outlines /First 6 0 R /Last 6 0 R /Count 1 >>",
            "<< /Title (Second) /Parent 5 0 R /Dest [4 0 R /Fit] >>",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            &stream,
        ];
        let object_count = objects.len() + 1;
        let mut pdf = String::from("%PDF-1.4\n");
        let mut xref = format!("xref\n0 {object_count}\n0000000000 65535 f \n");
        for (index, object) in objects.iter().enumerate() {
            xref.push_str(&format!("{:010} 00000 n \n", pdf.len()));
            pdf.push_str(&format!("{} 0 obj\n{object}\nendobj\n", index + 1));
        }
        let start = pdf.len();
        pdf.push_str(&format!(
            "{xref}trailer\n<< /Size {object_count} /Root 1 0 R >>\nstartxref\n{start}\n%%EOF\n"
        ));
        fs::write(&path, pdf).unwrap();

        let info = inspect(&path).unwrap();
        assert_eq!(info.pages, 2);
        assert_eq!(info.outline.get(&2).map(String::as_str), Some("Second"));
        let progress = RenderProgress::default();
        let images = render(&path, info.pages, &progress).unwrap();
        assert_eq!(progress.completed(), 2);
        assert!(images[0].preview.pixel_size().y > images[0].preview.pixel_size().x);
        assert!(images[1].preview.pixel_size().x > images[1].preview.pixel_size().y);
        let source = serde_json::to_value(&images[0].svg).unwrap();
        assert!(source.as_str().unwrap().contains("<path"));

        progress.cancel();
        let cancelled = render(&path, info.pages, &progress).err().unwrap();
        assert_eq!(cancelled.kind(), io::ErrorKind::Interrupted);
    }
}
