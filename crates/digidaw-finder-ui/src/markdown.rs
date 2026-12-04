//! Markdown → model blok sederhana (tanpa GPUI) yang dirender oleh `markdown_view`.
//!
//! Parser: `pulldown-cmark` (CommonMark + tabel, strikethrough, task list). Model sengaja datar:
//! setiap blok punya kedalaman (`depth`) untuk daftar/kutipan bertingkat, dan teks inline dengan
//! rentang gaya, sehingga render cukup satu elemen per blok.

use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpanStyle {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    pub link: bool,
}

impl SpanStyle {
    fn is_plain(&self) -> bool {
        *self == Self::default()
    }
}

/// Teks satu blok dengan rentang gaya (byte) dan tautan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Inline {
    pub text: String,
    pub spans: Vec<(Range<usize>, SpanStyle)>,
    pub links: Vec<(Range<usize>, String)>,
}

impl Inline {
    fn push(&mut self, s: &str, style: SpanStyle) {
        if s.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(s);
        let range = start..self.text.len();
        if style.is_plain() {
            return;
        }
        match self.spans.last_mut() {
            Some((r, st)) if r.end == start && *st == style => r.end = range.end,
            _ => self.spans.push((range, style)),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BlockKind {
    Heading(u8),
    Paragraph,
    /// Baris pertama item daftar; `marker` = "•", "3.", "☐", "☑".
    ListItem {
        marker: String,
    },
    Code {
        lang: Option<String>,
    },
    Rule,
    /// Baris tabel; `header` untuk baris judul.
    Table {
        rows: Vec<Vec<Inline>>,
        header: bool,
    },
    /// Paragraf yang hanya berisi gambar.
    Image {
        url: String,
        alt: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: BlockKind,
    /// Tingkat daftar bertingkat (0 = tidak di dalam daftar).
    pub depth: usize,
    /// Di dalam kutipan (`>`).
    pub quote: bool,
    pub inline: Inline,
}

struct ListCtx {
    next: Option<u64>,
}

#[derive(Default)]
struct Builder {
    blocks: Vec<Block>,
    cur: Inline,
    style: Vec<SpanStyle>,
    links: Vec<(usize, String)>,
    lists: Vec<ListCtx>,
    quote: usize,
    heading: Option<u8>,
    /// Marker item yang belum dipakai blok pertama item.
    marker: Option<String>,
    code: Option<(Option<String>, String)>,
    table: Option<(Vec<Vec<Inline>>, bool)>,
    /// Gambar di paragraf saat ini: (url, awal teks alt).
    images: Vec<(String, usize)>,
    image_depth: usize,
}

impl Builder {
    fn style(&self) -> SpanStyle {
        self.style.last().copied().unwrap_or_default()
    }

    fn with(&mut self, f: impl FnOnce(&mut SpanStyle)) {
        let mut s = self.style();
        f(&mut s);
        self.style.push(s);
    }

    fn text(&mut self, s: &str) {
        if let Some((_, code)) = &mut self.code {
            code.push_str(s);
            return;
        }
        let style = self.style();
        self.cur.push(s, style);
    }

    /// Tutup teks yang sedang dikumpulkan menjadi blok.
    fn flush(&mut self) {
        let inline = std::mem::take(&mut self.cur);
        let images = std::mem::take(&mut self.images);
        let depth = self.lists.len();
        let quote = self.quote > 0;
        if let Some(level) = self.heading {
            self.blocks.push(Block {
                kind: BlockKind::Heading(level),
                depth,
                quote,
                inline,
            });
            return;
        }
        if inline.is_empty() && self.marker.is_none() {
            return;
        }
        // Paragraf yang isinya hanya satu gambar → blok gambar.
        if let [(url, start)] = images.as_slice()
            && *start == 0
            && self.marker.is_none()
        {
            self.blocks.push(Block {
                kind: BlockKind::Image {
                    url: url.clone(),
                    alt: inline.text.trim().to_string(),
                },
                depth,
                quote,
                inline: Inline::default(),
            });
            return;
        }
        let kind = match self.marker.take() {
            Some(marker) => BlockKind::ListItem { marker },
            None => BlockKind::Paragraph,
        };
        self.blocks.push(Block {
            kind,
            depth,
            quote,
            inline,
        });
    }

    fn push_plain(&mut self, kind: BlockKind) {
        self.blocks.push(Block {
            kind,
            depth: self.lists.len(),
            quote: self.quote > 0,
            inline: Inline::default(),
        });
    }

    fn event(&mut self, ev: Event<'_>) {
        match ev {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(t) => self.text(&t),
            Event::Code(t) => {
                self.with(|s| s.code = true);
                self.text(&t);
                self.style.pop();
            }
            Event::InlineMath(t) | Event::DisplayMath(t) => {
                self.with(|s| s.code = true);
                self.text(&t);
                self.style.pop();
            }
            Event::Html(t) | Event::InlineHtml(t) => {
                // HTML tidak dirender; komentar disembunyikan, sisanya tampil sebagai kode.
                let t = t.trim_end_matches('\n');
                if !t.trim_start().starts_with("<!--") {
                    self.with(|s| s.code = true);
                    self.text(t);
                    self.style.pop();
                }
            }
            Event::FootnoteReference(t) => self.text(&format!("[^{t}]")),
            Event::SoftBreak => self.text(" "),
            Event::HardBreak => self.text("\n"),
            Event::Rule => {
                self.flush();
                self.push_plain(BlockKind::Rule);
            }
            Event::TaskListMarker(done) => {
                self.marker = Some(if done { "☑" } else { "☐" }.into());
            }
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {}
            Tag::Heading { level, .. } => {
                self.flush();
                self.heading = Some(heading_level(level));
            }
            Tag::BlockQuote(_) => {
                self.flush();
                self.quote += 1;
            }
            Tag::CodeBlock(kind) => {
                self.flush();
                let lang = match kind {
                    CodeBlockKind::Fenced(l) if !l.trim().is_empty() => {
                        Some(l.split_whitespace().next().unwrap_or("").to_string())
                    }
                    _ => None,
                };
                self.code = Some((lang, String::new()));
            }
            Tag::List(start) => {
                // Teks item induk ditutup sebelum daftar anak dimulai.
                self.flush();
                self.lists.push(ListCtx { next: start });
            }
            Tag::Item => {
                self.flush();
                let marker = match self.lists.last_mut() {
                    Some(ListCtx { next: Some(n) }) => {
                        let m = format!("{n}.");
                        *n += 1;
                        m
                    }
                    _ => "•".into(),
                };
                self.marker = Some(marker);
            }
            Tag::Table(_) => {
                self.flush();
                self.table = Some((Vec::new(), false));
            }
            Tag::TableHead => {
                if let Some((rows, header)) = &mut self.table {
                    rows.push(Vec::new());
                    *header = true;
                }
            }
            Tag::TableRow => {
                if let Some((rows, _)) = &mut self.table {
                    rows.push(Vec::new());
                }
            }
            Tag::TableCell => self.cur = Inline::default(),
            Tag::Emphasis => self.with(|s| s.italic = true),
            Tag::Strong => self.with(|s| s.bold = true),
            Tag::Strikethrough => self.with(|s| s.strike = true),
            Tag::Link { dest_url, .. } => {
                self.links.push((self.cur.text.len(), dest_url.to_string()));
                self.with(|s| s.link = true);
            }
            Tag::Image { dest_url, .. } => {
                self.images
                    .push((dest_url.to_string(), self.cur.text.len()));
                self.image_depth += 1;
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph => self.flush(),
            TagEnd::Heading(_) => {
                self.flush();
                self.heading = None;
            }
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                if let Some((lang, text)) = self.code.take() {
                    let mut b = Inline::default();
                    b.push(text.trim_end_matches('\n'), SpanStyle::default());
                    self.blocks.push(Block {
                        kind: BlockKind::Code { lang },
                        depth: self.lists.len(),
                        quote: self.quote > 0,
                        inline: b,
                    });
                }
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
            }
            TagEnd::Item => self.flush(),
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.cur);
                if let Some((rows, _)) = &mut self.table
                    && let Some(row) = rows.last_mut()
                {
                    row.push(cell);
                }
            }
            TagEnd::Table => {
                if let Some((rows, header)) = self.table.take() {
                    self.blocks.push(Block {
                        kind: BlockKind::Table { rows, header },
                        depth: self.lists.len(),
                        quote: self.quote > 0,
                        inline: Inline::default(),
                    });
                }
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                self.style.pop();
            }
            TagEnd::Link => {
                self.style.pop();
                if let Some((start, url)) = self.links.pop() {
                    let end = self.cur.text.len();
                    if end > start {
                        self.cur.links.push((start..end, url));
                    }
                }
            }
            TagEnd::Image => {
                self.image_depth = self.image_depth.saturating_sub(1);
            }
            _ => {}
        }
    }
}

fn heading_level(l: HeadingLevel) -> u8 {
    match l {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

pub fn parse(text: &str) -> Vec<Block> {
    let opts = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES;
    let mut b = Builder::default();
    for ev in Parser::new_ext(text, opts) {
        b.event(ev);
    }
    b.flush();
    b.blocks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(blocks: &[Block]) -> Vec<&BlockKind> {
        blocks.iter().map(|b| &b.kind).collect()
    }

    #[test]
    fn headings_paragraphs_and_inline_styles() {
        let b = parse("# Title\n\nSome **bold** and *it* `code` ~~gone~~ [link](https://x.y).\n");
        assert_eq!(kinds(&b), [&BlockKind::Heading(1), &BlockKind::Paragraph]);
        assert_eq!(b[0].inline.text, "Title");
        let p = &b[1].inline;
        assert_eq!(p.text, "Some bold and it code gone link.");
        let styled: Vec<(&str, SpanStyle)> = p
            .spans
            .iter()
            .map(|(r, s)| (&p.text[r.clone()], *s))
            .collect();
        assert_eq!(
            styled[0],
            (
                "bold",
                SpanStyle {
                    bold: true,
                    ..Default::default()
                }
            )
        );
        assert_eq!(styled[1].0, "it");
        assert!(styled[2].1.code && styled[3].1.strike && styled[4].1.link);
        assert_eq!(
            p.links,
            [(
                p.text.find("link").unwrap()..p.text.len() - 1,
                "https://x.y".to_string()
            )]
        );
    }

    #[test]
    fn nested_lists_tasks_and_quotes() {
        let md = "- one\n- two\n  1. a\n  2. b\n- [x] done\n- [ ] todo\n\n> quoted\n";
        let b = parse(md);
        let items: Vec<(String, usize, String)> = b
            .iter()
            .filter_map(|b| match &b.kind {
                BlockKind::ListItem { marker } => {
                    Some((marker.clone(), b.depth, b.inline.text.clone()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            items,
            [
                ("•".into(), 1, "one".into()),
                ("•".into(), 1, "two".into()),
                ("1.".into(), 2, "a".into()),
                ("2.".into(), 2, "b".into()),
                ("☑".into(), 1, "done".into()),
                ("☐".into(), 1, "todo".into()),
            ]
        );
        let q = b.last().unwrap();
        assert!(q.quote && q.inline.text == "quoted" && q.depth == 0);
    }

    #[test]
    fn code_rule_table_image() {
        let md = "```rust title\nfn main() {}\n```\n\n---\n\n| A | B |\n|---|---|\n| 1 | **2** |\n\n![logo](img/logo.png)\n";
        let b = parse(md);
        assert_eq!(
            b[0].kind,
            BlockKind::Code {
                lang: Some("rust".into())
            }
        );
        assert_eq!(b[0].inline.text, "fn main() {}");
        assert_eq!(b[1].kind, BlockKind::Rule);
        let BlockKind::Table { rows, header } = &b[2].kind else {
            panic!("table expected: {:?}", b[2])
        };
        assert!(*header);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1][1].text, "2");
        assert!(rows[1][1].spans[0].1.bold);
        assert_eq!(
            b[3].kind,
            BlockKind::Image {
                url: "img/logo.png".into(),
                alt: "logo".into()
            }
        );
    }

    #[test]
    fn html_and_empty_input() {
        assert!(parse("").is_empty());
        let b = parse("<!-- hidden -->\n\ntext <b>x</b>\n");
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].inline.text, "text <b>x</b>");
    }
}
