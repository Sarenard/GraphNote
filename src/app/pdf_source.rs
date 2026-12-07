use std::{
    collections::BTreeMap,
    fs, io,
    path::Path,
    process::{Command, Output},
};

use crate::board::items::RasterImage;

pub(super) struct PdfInfo {
    pub pages: usize,
    pub outline: BTreeMap<usize, String>,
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

pub(super) fn render(path: &Path, pages: usize) -> io::Result<Vec<RasterImage>> {
    let output = tempfile::tempdir()?;
    run(Command::new("pdftoppm")
        .args(["-png", "-cropbox", "-scale-to", "1800"])
        .arg(path)
        .arg(output.path().join("page")))?;
    let mut files = fs::read_dir(output.path())?
        .map(|entry| entry.map(|entry| entry.path()))
        .collect::<io::Result<Vec<_>>>()?;
    // Poppler zero-pads every page number to the same width.
    files.sort_unstable();
    if files.len() != pages {
        return Err(io::Error::other(
            "Le PDF a changé ou certaines pages sont illisibles.",
        ));
    }
    files
        .into_iter()
        .map(|path| RasterImage::from_png(fs::read(path)?).map_err(io::Error::other))
        .collect()
}

fn run(command: &mut Command) -> io::Result<Output> {
    let program = command.get_program().to_string_lossy().into_owned();
    let output = command.env("LC_ALL", "C").output().map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            io::Error::other(format!(
                "{program} est introuvable. Installez les outils Poppler (poppler-utils)."
            ))
        } else {
            error
        }
    })?;
    if !output.status.success() {
        let error = String::from_utf8_lossy(&output.stderr);
        return Err(io::Error::other(format!("{program} : {}", error.trim())));
    }
    Ok(output)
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
        let images = render(&path, info.pages).unwrap();
        assert!(images[0].pixel_size().y > images[0].pixel_size().x);
        assert!(images[1].pixel_size().x > images[1].pixel_size().y);
    }
}
