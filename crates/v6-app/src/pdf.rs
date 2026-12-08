//! A small PDF writer: pages of rectangles, lines and text in the standard
//! Helvetica fonts. No dependencies; coordinates are in points from the
//! top-left corner of the page.

use std::fmt::Write as _;

/// An RGB colour, each part 0–255.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    fn ops(self) -> String {
        let f = |v: u8| v as f32 / 255.0;
        format!("{:.3} {:.3} {:.3}", f(self.0), f(self.1), f(self.2))
    }
}

/// Helvetica glyph widths (1/1000 em) for ASCII 32–126.
const WIDTHS: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556,
    556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667,
    611, 778, 722, 278, 500, 667, 556, 833, 722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667,
    667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500,
    222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584,
];

/// Width of `text` in points at `size` (bold is a little wider).
pub fn text_width(text: &str, size: f32, bold: bool) -> f32 {
    let em: u32 = text
        .chars()
        .map(|c| match c as u32 {
            n @ 32..=126 => WIDTHS[(n - 32) as usize] as u32,
            _ => 556,
        })
        .sum();
    em as f32 / 1000.0 * size * if bold { 1.06 } else { 1.0 }
}

/// Shorten `text` with "…" so it fits in `width` points.
pub fn fit(text: &str, size: f32, bold: bool, width: f32) -> String {
    if text_width(text, size, bold) <= width {
        return text.to_string();
    }
    let mut out: String = text.to_string();
    while !out.is_empty() && text_width(&format!("{out}..."), size, bold) > width {
        out.pop();
    }
    format!("{}...", out.trim_end())
}

pub struct Page {
    h: f32,
    ops: Vec<u8>,
}

impl Page {
    fn push(&mut self, s: &str) {
        self.ops.extend_from_slice(s.as_bytes());
    }

    pub fn fill_rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgb) {
        let s = format!(
            "{} rg {:.2} {:.2} {:.2} {:.2} re f\n",
            c.ops(),
            x,
            self.h - y - h,
            w,
            h
        );
        self.push(&s);
    }

    pub fn stroke_rect(&mut self, x: f32, y: f32, w: f32, h: f32, width: f32, c: Rgb) {
        let s = format!(
            "{} RG {width:.2} w {:.2} {:.2} {:.2} {:.2} re S\n",
            c.ops(),
            x,
            self.h - y - h,
            w,
            h
        );
        self.push(&s);
    }

    pub fn line(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, width: f32, c: Rgb) {
        let s = format!(
            "{} RG {width:.2} w {:.2} {:.2} m {:.2} {:.2} l S\n",
            c.ops(),
            x1,
            self.h - y1,
            x2,
            self.h - y2
        );
        self.push(&s);
    }

    /// A filled polygon (for milestone diamonds and summary ends).
    pub fn fill_poly(&mut self, pts: &[(f32, f32)], c: Rgb) {
        let Some(((x0, y0), rest)) = pts.split_first() else {
            return;
        };
        let mut s = format!("{} rg {:.2} {:.2} m ", c.ops(), x0, self.h - y0);
        for (x, y) in rest {
            let _ = write!(s, "{:.2} {:.2} l ", x, self.h - y);
        }
        s.push_str("h f\n");
        self.push(&s);
    }

    /// Text with its baseline at `y`.
    pub fn text(&mut self, x: f32, y: f32, size: f32, bold: bool, c: Rgb, text: &str) {
        let font = if bold { "F2" } else { "F1" };
        let head = format!(
            "BT {} rg /{font} {size:.1} Tf {:.2} {:.2} Td (",
            c.ops(),
            x,
            self.h - y
        );
        self.push(&head);
        for ch in text.chars() {
            // WinAnsi covers Latin-1 (plus a few others); the rest become "?".
            let b = match ch {
                '(' | ')' | '\\' => {
                    self.ops.push(b'\\');
                    ch as u8
                }
                '\u{2026}' => 0x85,
                '\u{2013}' => 0x96,
                '\u{2014}' => 0x97,
                '\u{2018}' => 0x91,
                '\u{2019}' => 0x92,
                '\u{201C}' => 0x93,
                '\u{201D}' => 0x94,
                c if (c as u32) < 32 => b' ',
                c if (c as u32) < 256 => c as u8,
                _ => b'?',
            };
            self.ops.push(b);
        }
        self.push(") Tj ET\n");
    }

    pub fn text_right(&mut self, right: f32, y: f32, size: f32, bold: bool, c: Rgb, t: &str) {
        let w = text_width(t, size, bold);
        self.text(right - w, y, size, bold, c, t);
    }
}

/// A document of equally sized pages.
pub struct Pdf {
    pub width: f32,
    pub height: f32,
    pages: Vec<Page>,
    title: String,
}

impl Pdf {
    pub fn new(width: f32, height: f32, title: &str) -> Self {
        Self {
            width,
            height,
            pages: Vec::new(),
            title: title.to_string(),
        }
    }

    pub fn add_page(&mut self) -> &mut Page {
        self.pages.push(Page {
            h: self.height,
            ops: Vec::new(),
        });
        self.pages.last_mut().expect("just pushed")
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out: Vec<u8> = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets: Vec<usize> = Vec::new();
        let mut obj = |out: &mut Vec<u8>, body: &[u8]| {
            offsets.push(out.len());
            let n = offsets.len();
            out.extend_from_slice(format!("{n} 0 obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        };
        // 1 catalog, 2 pages, 3–4 fonts, 5 info, then (page, content) pairs.
        let n = self.pages.len();
        let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 6 + 2 * i)).collect();
        obj(&mut out, b"<< /Type /Catalog /Pages 2 0 R >>");
        obj(
            &mut out,
            format!(
                "<< /Type /Pages /Count {n} /Kids [{}] /MediaBox [0 0 {:.0} {:.0}] >>",
                kids.join(" "),
                self.width,
                self.height
            )
            .as_bytes(),
        );
        for name in ["Helvetica", "Helvetica-Bold"] {
            obj(
                &mut out,
                format!(
                    "<< /Type /Font /Subtype /Type1 /BaseFont /{name} /Encoding /WinAnsiEncoding >>"
                )
                .as_bytes(),
            );
        }
        let title: String = self
            .title
            .chars()
            .filter(|c| c.is_ascii() && !c.is_ascii_control())
            .map(|c| {
                if matches!(c, '(' | ')' | '\\') {
                    ' '
                } else {
                    c
                }
            })
            .collect();
        obj(
            &mut out,
            format!("<< /Title ({title}) /Producer (Verano 6) >>").as_bytes(),
        );
        for (i, p) in self.pages.iter().enumerate() {
            obj(
                &mut out,
                format!(
                    "<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> /Contents {} 0 R >>",
                    7 + 2 * i
                )
                .as_bytes(),
            );
            let mut body = format!("<< /Length {} >>\nstream\n", p.ops.len()).into_bytes();
            body.extend_from_slice(&p.ops);
            body.extend_from_slice(b"\nendstream");
            obj(&mut out, &body);
        }
        let xref = out.len();
        let mut tail = format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1);
        for o in &offsets {
            let _ = writeln!(tail, "{o:010} 00000 n ");
        }
        let _ = write!(
            tail,
            "trailer\n<< /Size {} /Root 1 0 R /Info 5 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            offsets.len() + 1
        );
        out.extend_from_slice(tail.as_bytes());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_a_well_formed_pdf() {
        let mut pdf = Pdf::new(842.0, 595.0, "Test (1)");
        let p = pdf.add_page();
        p.fill_rect(10.0, 10.0, 100.0, 20.0, Rgb(200, 0, 0));
        p.text(20.0, 25.0, 10.0, true, Rgb(0, 0, 0), "Café (x) \\ — 中");
        pdf.add_page()
            .line(0.0, 0.0, 100.0, 100.0, 1.0, Rgb(0, 0, 0));
        let b = pdf.to_bytes();
        let s = String::from_utf8_lossy(&b);
        assert!(s.starts_with("%PDF-1.4"));
        assert!(s.contains("/Count 2"));
        assert!(s.contains("\\(x\\) \\\\"));
        // Every xref offset points at its object.
        let x = s.rfind("startxref\n").unwrap();
        let xref: usize = s[x + 10..].lines().next().unwrap().parse().unwrap();
        let table = &b[xref..];
        let table = String::from_utf8_lossy(table);
        for (n, line) in table.lines().skip(3).take(9).enumerate() {
            let off: usize = line[..10].parse().unwrap();
            let want = format!("{} 0 obj", n + 1);
            assert!(b[off..].starts_with(want.as_bytes()), "object {}", n + 1);
        }
    }

    #[test]
    fn fitting_text() {
        assert_eq!(fit("Short", 10.0, false, 100.0), "Short");
        let f = fit("A very long activity name indeed", 10.0, false, 60.0);
        assert!(f.ends_with("...") && text_width(&f, 10.0, false) <= 60.0);
    }
}
