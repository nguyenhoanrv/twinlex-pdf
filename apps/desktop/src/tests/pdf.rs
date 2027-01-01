//! Small PDFs, written on the spot.

use std::path::PathBuf;

use tempfile::TempDir;

/// A page in points with lines of 12 pt Helvetica: x and baseline from the bottom left corner.
#[derive(Clone)]
pub struct Page {
    pub size: (u32, u32),
    pub rotate: i32,
    pub lines: Vec<(u32, u32, &'static str)>,
}

impl Page {
    pub fn new(lines: &[(u32, u32, &'static str)]) -> Self {
        Self { size: (600, 800), rotate: 0, lines: lines.to_vec() }
    }
}

/// An entry of the table of contents: its title, the page it points to and how far down (points from the top).
pub type Entry = (&'static str, usize, u32);

/// `outline` is a flat table of contents.
fn bytes(pages: &[Page], outline: &[Entry]) -> Vec<u8> {
    let kids: Vec<String> = (0..pages.len()).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
    let mut objects = vec![
        if outline.is_empty() {
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned()
        } else {
            format!("<< /Type /Catalog /Pages 2 0 R /Outlines {} 0 R >>", 4 + 2 * pages.len())
        },
        format!("<< /Type /Pages /Count {} /Kids [{}] >>", pages.len(), kids.join(" ")),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    for (i, page) in pages.iter().enumerate() {
        let (w, h) = page.size;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Rotate {} /Resources << /Font << /F 3 0 R >> >> /Contents {} 0 R >>",
            page.rotate,
            5 + 2 * i
        ));
        let text: String = page.lines.iter().map(|(x, y, t)| format!("BT /F 12 Tf {x} {y} Td ({t}) Tj ET\n")).collect();
        objects.push(format!("<< /Length {} >>\nstream\n{text}\nendstream", text.len() + 1));
    }
    if !outline.is_empty() {
        let root = objects.len() + 1;
        objects.push(format!("<< /Type /Outlines /First {} 0 R /Last {} 0 R /Count {} >>", root + 1, root + outline.len(), outline.len()));
        for (i, (title, page, down)) in outline.iter().enumerate() {
            let next = if i + 1 < outline.len() { format!("/Next {} 0 R", root + i + 2) } else { String::new() };
            let top = pages[*page].size.1 - down;
            objects.push(format!("<< /Title ({title}) /Parent {root} 0 R {next} /Dest [{} 0 R /XYZ 0 {top} 0] >>", 4 + 2 * page));
        }
    }
    let mut pdf = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
    }
    let xref = pdf.len();
    pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
    for offset in &offsets {
        pdf.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    pdf.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).bytes());
    pdf
}

/// A directory that lives as long as the test, for its files.
pub struct Files(TempDir);

impl Files {
    pub fn new() -> Self {
        Self(tempfile::tempdir().unwrap())
    }

    pub fn write(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.path().join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    pub fn pdf(&self, name: &str, pages: &[Page]) -> PathBuf {
        self.write(name, bytes(pages, &[]))
    }

    pub fn pdf_with_outline(&self, name: &str, pages: &[Page], outline: &[Entry]) -> PathBuf {
        self.write(name, bytes(pages, outline))
    }

    /// `<name>.pdf` with its translation beside it, as the core leaves them. `pages` are the translated ones, `None` for all.
    pub fn book(&self, name: &str, source: &[Page], translation: &[Page], map: &str, pages: Option<&str>) -> PathBuf {
        let folder = format!("{name}-vi");
        std::fs::create_dir_all(self.0.path().join(&folder)).unwrap();
        let result = serde_json::json!({
            "status": "ok", "finished_at": "2027-01-01T08:00:00+07:00", "out_dir": self.0.path().join(&folder), "pages": pages,
            "total_pages": source.len(), "title": "A paper", "title_vi": "Một bài báo", "model": "test", "paragraph_count": 3,
        });
        self.write(&format!("{folder}/result.json"), result.to_string());
        self.write(&format!("{folder}/paragraphs.json"), map);
        self.pdf(&format!("{folder}/{name}.vi.mono.pdf"), translation);
        self.pdf(&format!("{name}.pdf"), source)
    }
}
