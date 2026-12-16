//! Editor teks multi-baris dengan soft wrap dan dukungan IME (untuk mode Edit Markdown).
//!
//! Dibangun dari pola [`crate::text_input`] (yang diadaptasi dari `examples/input.rs` GPUI):
//! teks dibentuk dengan `shape_text` per paragraf (dipisah `\n`) dengan lebar bungkus = lebar
//! elemen. Hanya baris yang terlihat yang digambar. Undo sendiri (snapshot), terpisah dari undo
//! operasi file.

use std::ops::Range;
use std::time::{Duration, Instant};

use gpui::{
    App, Bounds, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler, Entity,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, KeyBinding,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point,
    ScrollHandle, SharedString, Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window,
    WrappedLine, actions, div, fill, point, prelude::*, px, relative, size,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::theme::Theme;

actions!(
    text_area,
    [
        Backspace,
        Delete,
        DeleteWordLeft,
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        LineStart,
        LineEnd,
        SelectLineStart,
        SelectLineEnd,
        DocStart,
        DocEnd,
        SelectDocStart,
        SelectDocEnd,
        SelectAll,
        Newline,
        Indent,
        Paste,
        Cut,
        Copy,
        Undo,
        Redo,
        Save,
        Close,
    ]
);

pub fn bindings() -> Vec<KeyBinding> {
    let c = Some("TextArea");
    vec![
        KeyBinding::new("backspace", Backspace, c),
        KeyBinding::new("shift-backspace", Backspace, c),
        KeyBinding::new("alt-backspace", DeleteWordLeft, c),
        KeyBinding::new("delete", Delete, c),
        KeyBinding::new("left", Left, c),
        KeyBinding::new("right", Right, c),
        KeyBinding::new("up", Up, c),
        KeyBinding::new("down", Down, c),
        KeyBinding::new("shift-left", SelectLeft, c),
        KeyBinding::new("shift-right", SelectRight, c),
        KeyBinding::new("shift-up", SelectUp, c),
        KeyBinding::new("shift-down", SelectDown, c),
        KeyBinding::new("alt-left", WordLeft, c),
        KeyBinding::new("alt-right", WordRight, c),
        KeyBinding::new("alt-shift-left", SelectWordLeft, c),
        KeyBinding::new("alt-shift-right", SelectWordRight, c),
        KeyBinding::new("secondary-left", LineStart, c),
        KeyBinding::new("secondary-right", LineEnd, c),
        KeyBinding::new("home", LineStart, c),
        KeyBinding::new("end", LineEnd, c),
        KeyBinding::new("secondary-shift-left", SelectLineStart, c),
        KeyBinding::new("secondary-shift-right", SelectLineEnd, c),
        KeyBinding::new("secondary-up", DocStart, c),
        KeyBinding::new("secondary-down", DocEnd, c),
        KeyBinding::new("secondary-shift-up", SelectDocStart, c),
        KeyBinding::new("secondary-shift-down", SelectDocEnd, c),
        KeyBinding::new("secondary-a", SelectAll, c),
        KeyBinding::new("enter", Newline, c),
        KeyBinding::new("shift-enter", Newline, c),
        KeyBinding::new("tab", Indent, c),
        KeyBinding::new("secondary-v", Paste, c),
        KeyBinding::new("secondary-c", Copy, c),
        KeyBinding::new("secondary-x", Cut, c),
        KeyBinding::new("secondary-z", Undo, c),
        KeyBinding::new("secondary-shift-z", Redo, c),
        KeyBinding::new("secondary-s", Save, c),
        KeyBinding::new("escape", Close, c),
    ]
}

/// Event untuk pemilik editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAreaEvent {
    Changed,
    Save,
    Close,
}

const INDENT: &str = "  ";
const UNDO_LIMIT: usize = 200;
/// Ketikan berurutan dalam jeda ini digabung menjadi satu langkah undo.
const UNDO_GROUP: Duration = Duration::from_millis(800);
const LINE_HEIGHT: f32 = 20.;

#[derive(Clone)]
struct Snapshot {
    text: String,
    selection: Range<usize>,
}

/// Satu paragraf (dipisah `\n`) yang sudah dibentuk.
struct LineLayout {
    line: WrappedLine,
    start: usize,
    y: Pixels,
    height: Pixels,
}

pub struct TextArea {
    focus_handle: FocusHandle,
    content: String,
    placeholder: SharedString,
    selected_range: Range<usize>,
    selection_reversed: bool,
    marked_range: Option<Range<usize>>,
    /// Posisi x yang dipertahankan saat bergerak naik/turun.
    goal_x: Option<Pixels>,
    lines: Vec<LineLayout>,
    last_bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last_edit: Option<Instant>,
    /// Gulir agar kursor terlihat setelah gambar berikutnya.
    reveal_cursor: bool,
    scroll: ScrollHandle,
}

impl EventEmitter<TextAreaEvent> for TextArea {}

impl TextArea {
    pub fn new(cx: &mut Context<Self>, text: &str, placeholder: &str) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            content: text.to_string(),
            placeholder: SharedString::from(placeholder.to_string()),
            selected_range: 0..0,
            selection_reversed: false,
            marked_range: None,
            goal_x: None,
            lines: Vec::new(),
            last_bounds: None,
            is_selecting: false,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            reveal_cursor: false,
            scroll: ScrollHandle::new(),
        }
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    /// Ganti seluruh isi (mis. setelah memuat ulang dari disk). Riwayat undo dihapus.
    pub fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.content = text.to_string();
        self.selected_range = 0..0;
        self.marked_range = None;
        self.undo.clear();
        self.redo.clear();
        self.last_edit = None;
        cx.notify();
    }

    // ---- Undo -----------------------------------------------------------------------------

    fn snapshot(&self) -> Snapshot {
        Snapshot {
            text: self.content.clone(),
            selection: self.selected_range.clone(),
        }
    }

    /// Catat keadaan sebelum perubahan. `group`: boleh digabung dengan ketikan sebelumnya.
    fn record(&mut self, group: bool) {
        let now = Instant::now();
        let joined = group && self.last_edit.is_some_and(|t| now - t < UNDO_GROUP);
        if !joined {
            self.undo.push(self.snapshot());
            if self.undo.len() > UNDO_LIMIT {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last_edit = group.then_some(now);
    }

    fn restore(&mut self, s: Snapshot, cx: &mut Context<Self>) {
        self.content = s.text;
        self.selected_range = s.selection;
        self.selection_reversed = false;
        self.marked_range = None;
        self.last_edit = None;
        self.changed(cx);
    }

    fn undo(&mut self, _: &Undo, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = self.undo.pop() {
            self.redo.push(self.snapshot());
            self.restore(s, cx);
        }
    }

    fn redo(&mut self, _: &Redo, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = self.redo.pop() {
            self.undo.push(self.snapshot());
            self.restore(s, cx);
        }
    }

    // ---- Edit -----------------------------------------------------------------------------

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.goal_x = None;
        self.reveal_cursor = true;
        cx.emit(TextAreaEvent::Changed);
        cx.notify();
    }

    /// Ganti `range` dengan `text` dan letakkan kursor sesudahnya.
    fn replace(&mut self, range: Range<usize>, text: &str, group: bool, cx: &mut Context<Self>) {
        self.record(group);
        self.content.replace_range(range.clone(), text);
        let end = range.start + text.len();
        self.selected_range = end..end;
        self.selection_reversed = false;
        self.marked_range = None;
        self.changed(cx);
    }

    fn insert(&mut self, text: &str, cx: &mut Context<Self>) {
        let range = self.selected_range.clone();
        self.replace(range, text, false, cx);
    }

    fn backspace(&mut self, _: &Backspace, _: &mut Window, cx: &mut Context<Self>) {
        let mut range = self.selected_range.clone();
        if range.is_empty() {
            range.start = self.previous_boundary(range.start);
        }
        if !range.is_empty() {
            self.replace(range, "", true, cx);
        }
    }

    fn delete_word_left(&mut self, _: &DeleteWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        let mut range = self.selected_range.clone();
        if range.is_empty() {
            range.start = self.word_left(range.start);
        }
        if !range.is_empty() {
            self.replace(range, "", false, cx);
        }
    }

    fn delete(&mut self, _: &Delete, _: &mut Window, cx: &mut Context<Self>) {
        let mut range = self.selected_range.clone();
        if range.is_empty() {
            range.end = self.next_boundary(range.end);
        }
        if !range.is_empty() {
            self.replace(range, "", true, cx);
        }
    }

    /// Enter: lanjutkan indentasi dan penanda daftar baris sebelumnya ("- ", "1. ", "> ").
    fn newline(&mut self, _: &Newline, _: &mut Window, cx: &mut Context<Self>) {
        let start = self.line_start(self.selected_range.start);
        let line = &self.content[start..self.selected_range.start];
        let prefix = continuation(line);
        // Item daftar kosong + Enter → akhiri daftar (hapus penandanya).
        if !prefix.is_empty() && line.trim() == prefix.trim() && self.selected_range.is_empty() {
            let range = start..self.selected_range.start;
            self.replace(range, "", false, cx);
            return;
        }
        self.insert(&format!("\n{prefix}"), cx);
    }

    fn indent(&mut self, _: &Indent, _: &mut Window, cx: &mut Context<Self>) {
        self.insert(INDENT, cx);
    }

    fn paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.insert(&text.replace("\r\n", "\n"), cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            let text = self.content[self.selected_range.clone()].to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn cut(&mut self, _: &Cut, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            let text = self.content[self.selected_range.clone()].to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            let range = self.selected_range.clone();
            self.replace(range, "", false, cx);
        }
    }

    fn save(&mut self, _: &Save, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextAreaEvent::Save);
    }

    fn close(&mut self, _: &Close, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(TextAreaEvent::Close);
    }

    // ---- Gerak kursor ---------------------------------------------------------------------

    fn cursor_offset(&self) -> usize {
        if self.selection_reversed {
            self.selected_range.start
        } else {
            self.selected_range.end
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected_range = offset..offset;
        self.selection_reversed = false;
        self.reveal_cursor = true;
        cx.notify()
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        if self.selection_reversed {
            self.selected_range.start = offset
        } else {
            self.selected_range.end = offset
        };
        if self.selected_range.end < self.selected_range.start {
            self.selection_reversed = !self.selection_reversed;
            self.selected_range = self.selected_range.end..self.selected_range.start;
        }
        self.reveal_cursor = true;
        cx.notify()
    }

    fn horizontal(&mut self, offset: usize, select: bool, cx: &mut Context<Self>) {
        self.goal_x = None;
        if select {
            self.select_to(offset, cx)
        } else {
            self.move_to(offset, cx)
        }
    }

    fn left(&mut self, _: &Left, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected_range.is_empty() {
            self.previous_boundary(self.cursor_offset())
        } else {
            self.selected_range.start
        };
        self.horizontal(to, false, cx);
    }

    fn right(&mut self, _: &Right, _: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected_range.is_empty() {
            self.next_boundary(self.cursor_offset())
        } else {
            self.selected_range.end
        };
        self.horizontal(to, false, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.previous_boundary(self.cursor_offset());
        self.horizontal(to, true, cx);
    }

    fn select_right(&mut self, _: &SelectRight, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.next_boundary(self.cursor_offset());
        self.horizontal(to, true, cx);
    }

    fn word_left_action(&mut self, _: &WordLeft, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.word_left(self.cursor_offset());
        self.horizontal(to, false, cx);
    }

    fn word_right_action(&mut self, _: &WordRight, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.word_right(self.cursor_offset());
        self.horizontal(to, false, cx);
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.word_left(self.cursor_offset());
        self.horizontal(to, true, cx);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.word_right(self.cursor_offset());
        self.horizontal(to, true, cx);
    }

    fn line_start_action(&mut self, _: &LineStart, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.line_start(self.cursor_offset());
        self.horizontal(to, false, cx);
    }

    fn line_end_action(&mut self, _: &LineEnd, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.line_end(self.cursor_offset());
        self.horizontal(to, false, cx);
    }

    fn select_line_start(&mut self, _: &SelectLineStart, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.line_start(self.cursor_offset());
        self.horizontal(to, true, cx);
    }

    fn select_line_end(&mut self, _: &SelectLineEnd, _: &mut Window, cx: &mut Context<Self>) {
        let to = self.line_end(self.cursor_offset());
        self.horizontal(to, true, cx);
    }

    fn doc_start(&mut self, _: &DocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.horizontal(0, false, cx);
    }

    fn doc_end(&mut self, _: &DocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.horizontal(self.content.len(), false, cx);
    }

    fn select_doc_start(&mut self, _: &SelectDocStart, _: &mut Window, cx: &mut Context<Self>) {
        self.horizontal(0, true, cx);
    }

    fn select_doc_end(&mut self, _: &SelectDocEnd, _: &mut Window, cx: &mut Context<Self>) {
        self.horizontal(self.content.len(), true, cx);
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selected_range = 0..self.content.len();
        self.selection_reversed = false;
        cx.notify();
    }

    fn vertical(&mut self, rows: f32, select: bool, cx: &mut Context<Self>) {
        let Some(pos) = self.position_for(self.cursor_offset()) else {
            return;
        };
        let x = *self.goal_x.get_or_insert(pos.x);
        let target = point(x, pos.y + px(LINE_HEIGHT * rows) + px(LINE_HEIGHT / 2.));
        let to = if target.y < px(0.) {
            0
        } else {
            self.index_for(target)
        };
        if select {
            self.select_to(to, cx)
        } else {
            self.move_to(to, cx)
        }
    }

    fn up(&mut self, _: &Up, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            return self.horizontal(self.selected_range.start, false, cx);
        }
        self.vertical(-1., false, cx);
    }

    fn down(&mut self, _: &Down, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selected_range.is_empty() {
            return self.horizontal(self.selected_range.end, false, cx);
        }
        self.vertical(1., false, cx);
    }

    fn select_up(&mut self, _: &SelectUp, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(-1., true, cx);
    }

    fn select_down(&mut self, _: &SelectDown, _: &mut Window, cx: &mut Context<Self>) {
        self.vertical(1., true, cx);
    }

    // ---- Mouse ----------------------------------------------------------------------------

    fn local(&self, position: Point<Pixels>) -> Option<Point<Pixels>> {
        let b = self.last_bounds?;
        Some(point(position.x - b.left(), position.y - b.top()))
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus_handle);
        let Some(p) = self.local(event.position) else {
            return;
        };
        let ix = self.index_for(p);
        self.goal_x = None;
        if event.click_count >= 2 {
            // Klik ganda: pilih kata.
            let (start, end) = (self.word_left(ix + 1).min(ix), self.word_right(ix));
            self.selected_range = start..end;
            self.selection_reversed = false;
            cx.notify();
            return;
        }
        self.is_selecting = true;
        if event.modifiers.shift {
            self.select_to(ix, cx);
        } else {
            self.move_to(ix, cx)
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting
            && let Some(p) = self.local(event.position)
        {
            let ix = self.index_for(p);
            self.select_to(ix, cx);
        }
    }

    // ---- Geometri -------------------------------------------------------------------------

    /// Posisi (relatif terhadap elemen) untuk offset byte.
    fn position_for(&self, offset: usize) -> Option<Point<Pixels>> {
        let lh = px(LINE_HEIGHT);
        let l = self
            .lines
            .iter()
            .rev()
            .find(|l| l.start <= offset)
            .or(self.lines.first())?;
        let local = offset.saturating_sub(l.start).min(l.line.len());
        let p = l.line.position_for_index(local, lh).unwrap_or_default();
        Some(point(p.x, p.y + l.y))
    }

    /// Offset byte terdekat untuk posisi (relatif terhadap elemen).
    fn index_for(&self, p: Point<Pixels>) -> usize {
        let lh = px(LINE_HEIGHT);
        let Some(l) = self
            .lines
            .iter()
            .find(|l| p.y < l.y + l.height)
            .or(self.lines.last())
        else {
            return 0;
        };
        let local = point(
            p.x.max(px(0.)),
            (p.y - l.y).max(px(0.)).min(l.height - px(1.)),
        );
        let ix = match l.line.closest_index_for_position(local, lh) {
            Ok(i) | Err(i) => i,
        };
        (l.start + ix.min(l.line.len())).min(self.content.len())
    }

    fn line_start(&self, offset: usize) -> usize {
        self.content[..offset].rfind('\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self, offset: usize) -> usize {
        self.content[offset..]
            .find('\n')
            .map_or(self.content.len(), |i| offset + i)
    }

    fn previous_boundary(&self, offset: usize) -> usize {
        self.content[..offset]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn next_boundary(&self, offset: usize) -> usize {
        self.content[offset..]
            .graphemes(true)
            .next()
            .map_or(self.content.len(), |g| offset + g.len())
    }

    fn word_left(&self, offset: usize) -> usize {
        let offset = offset.min(self.content.len());
        let mut start = 0;
        for (i, w) in self.content[..offset].split_word_bound_indices() {
            if w.chars().any(char::is_alphanumeric) {
                start = i;
            }
        }
        start
    }

    fn word_right(&self, offset: usize) -> usize {
        for (i, w) in self.content[offset..].split_word_bound_indices() {
            if w.chars().any(char::is_alphanumeric) {
                return offset + i + w.len();
            }
        }
        self.content.len()
    }

    // ---- UTF-16 (IME) ---------------------------------------------------------------------

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut utf8 = 0;
        let mut utf16 = 0;
        for ch in self.content.chars() {
            if utf16 >= offset {
                break;
            }
            utf16 += ch.len_utf16();
            utf8 += ch.len_utf8();
        }
        utf8
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        self.content[..offset.min(self.content.len())]
            .chars()
            .map(char::len_utf16)
            .sum()
    }

    fn range_to_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(r.start)..self.offset_to_utf16(r.end)
    }

    fn range_from_utf16(&self, r: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(r.start)..self.offset_from_utf16(r.end)
    }
}

/// Awalan yang diteruskan ke baris baru: indentasi + penanda daftar/kutipan.
fn continuation(line: &str) -> String {
    let indent: String = line
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect();
    let rest = &line[indent.len()..];
    for bullet in ["- [ ] ", "- [x] ", "* [ ] ", "- ", "* ", "+ ", "> "] {
        if rest.starts_with(bullet) {
            let b = bullet.replace("[x]", "[ ]");
            return format!("{indent}{b}");
        }
    }
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    if !digits.is_empty()
        && rest[digits.len()..].starts_with(". ")
        && let Ok(n) = digits.parse::<u64>()
    {
        return format!("{indent}{}. ", n + 1);
    }
    indent
}

impl EntityInputHandler for TextArea {
    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        actual_range: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range_utf16);
        actual_range.replace(self.range_to_utf16(&range));
        self.content.get(range).map(str::to_string)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.range_to_utf16(&self.selected_range),
            reversed: self.selection_reversed,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked_range.as_ref().map(|r| self.range_to_utf16(r))
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        self.marked_range = None;
    }

    fn replace_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        // Ketikan biasa digabung per kelompok undo; teks dari IME juga.
        let group = new_text.chars().count() <= 1 && !new_text.contains('\n');
        self.replace(range, new_text, group, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range_utf16: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = range_utf16
            .as_ref()
            .map(|r| self.range_from_utf16(r))
            .or(self.marked_range.clone())
            .unwrap_or(self.selected_range.clone());
        self.record(true);
        self.content.replace_range(range.clone(), new_text);
        self.marked_range =
            (!new_text.is_empty()).then(|| range.start..range.start + new_text.len());
        self.selected_range = new_selected_range_utf16
            .as_ref()
            .map(|r| {
                // Rentang relatif terhadap teks yang ditandai (UTF-16 di dalam `new_text`).
                let to8 = |u: usize| {
                    let mut b = 0;
                    let mut n = 0;
                    for ch in new_text.chars() {
                        if n >= u {
                            break;
                        }
                        n += ch.len_utf16();
                        b += ch.len_utf8();
                    }
                    b
                };
                range.start + to8(r.start)..range.start + to8(r.end)
            })
            .unwrap_or_else(|| range.start + new_text.len()..range.start + new_text.len());
        self.changed(cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range_utf16);
        let start = self.position_for(range.start)?;
        let end = self.position_for(range.end)?;
        Some(Bounds::from_corners(
            point(bounds.left() + start.x, bounds.top() + start.y),
            point(
                bounds.left() + end.x,
                bounds.top() + end.y + px(LINE_HEIGHT),
            ),
        ))
    }

    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let local = self.local(p)?;
        Some(self.offset_to_utf16(self.index_for(local)))
    }
}

// ---- Elemen -------------------------------------------------------------------------------

struct TextAreaElement {
    area: Entity<TextArea>,
}

impl IntoElement for TextAreaElement {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

fn shape(
    text: &str,
    placeholder: &SharedString,
    marked: Option<Range<usize>>,
    width: Pixels,
    window: &mut Window,
    cx: &App,
) -> Vec<LineLayout> {
    let theme = Theme::get(cx);
    let style = window.text_style();
    let font_size = style.font_size.to_pixels(window.rem_size());
    let (display, color): (SharedString, _) = if text.is_empty() {
        (placeholder.clone(), theme.text_muted)
    } else {
        (SharedString::from(text.to_string()), style.color)
    };
    let base = TextRun {
        len: display.len(),
        font: style.font(),
        color,
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let runs: Vec<TextRun> = match marked.filter(|_| !text.is_empty()) {
        Some(m) => [
            TextRun {
                len: m.start,
                ..base.clone()
            },
            TextRun {
                len: m.len(),
                underline: Some(UnderlineStyle {
                    color: Some(color),
                    thickness: px(1.),
                    wavy: false,
                }),
                ..base.clone()
            },
            TextRun {
                len: display.len() - m.end,
                ..base
            },
        ]
        .into_iter()
        .filter(|r| r.len > 0)
        .collect(),
        None => vec![base],
    };
    let lh = px(LINE_HEIGHT);
    let shaped = window
        .text_system()
        .shape_text(display, font_size, &runs, Some(width), None)
        .unwrap_or_default();
    let mut out = Vec::with_capacity(shaped.len());
    let (mut start, mut y) = (0, px(0.));
    for line in shaped {
        let height = line.size(lh).height.max(lh);
        let len = line.len();
        out.push(LineLayout {
            line,
            start,
            y,
            height,
        });
        start += len + 1;
        y += height;
    }
    out
}

impl Element for TextAreaElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        _cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        let area = self.area.clone();
        let id = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.unwrap_or(match available.width {
                gpui::AvailableSpace::Definite(w) => w,
                _ => px(600.),
            });
            let (text, placeholder) = {
                let a = area.read(cx);
                (a.content.clone(), a.placeholder.clone())
            };
            let lines = shape(&text, &placeholder, None, width, window, cx);
            let h = lines.last().map_or(px(LINE_HEIGHT), |l| l.y + l.height);
            size(width, h)
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let (text, placeholder, marked) = {
            let a = self.area.read(cx);
            (
                a.content.clone(),
                a.placeholder.clone(),
                a.marked_range.clone(),
            )
        };
        let lines = shape(&text, &placeholder, marked, bounds.size.width, window, cx);
        self.area.update(cx, |a, _| {
            a.lines = lines;
            a.last_bounds = Some(bounds);
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let theme = Theme::get(cx);
        let focus = self.area.read(cx).focus_handle.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.area.clone()),
            cx,
        );
        let lh = px(LINE_HEIGHT);
        let visible = window.content_mask().bounds;

        // Seleksi: per baris tampilan (termasuk baris hasil bungkus).
        let (sel, cursor) = {
            let a = self.area.read(cx);
            (a.selected_range.clone(), a.cursor_offset())
        };
        let mut quads = Vec::new();
        let mut caret = None;
        {
            let a = self.area.read(cx);
            if !sel.is_empty() {
                for l in &a.lines {
                    let line_end = l.start + l.line.len();
                    if sel.end < l.start || sel.start > line_end {
                        continue;
                    }
                    let mut row_start = l.start;
                    let boundaries: Vec<usize> = l
                        .line
                        .wrap_boundaries()
                        .iter()
                        .map(|b| {
                            l.start
                                + l.line.unwrapped_layout.runs[b.run_ix].glyphs[b.glyph_ix].index
                        })
                        .chain(std::iter::once(line_end))
                        .collect();
                    for row_end in boundaries {
                        let s = sel.start.max(row_start);
                        let e = sel.end.min(row_end);
                        if s <= e
                            && !(s == e && sel.end <= row_start)
                            && let Some(p0) = a.position_for(s)
                        {
                            let x1 = if sel.end > row_end {
                                bounds.size.width
                            } else {
                                a.position_for(e).map_or(p0.x, |p| p.x).max(p0.x)
                            };
                            // Baris kosong yang terpilih tetap terlihat.
                            let x1 = if x1 <= p0.x { p0.x + px(6.) } else { x1 };
                            quads.push(fill(
                                Bounds::from_corners(
                                    point(bounds.left() + p0.x, bounds.top() + p0.y),
                                    point(bounds.left() + x1, bounds.top() + p0.y + lh),
                                ),
                                theme.accent_soft,
                            ));
                        }
                        row_start = row_end;
                    }
                }
            } else if let Some(p) = a.position_for(cursor) {
                caret = Some(Bounds::new(
                    point(bounds.left() + p.x, bounds.top() + p.y),
                    size(px(1.5), lh),
                ));
            }
        }
        for q in quads {
            window.paint_quad(q);
        }

        let lines: Vec<(WrappedLine, Pixels, Pixels)> = self
            .area
            .read(cx)
            .lines
            .iter()
            .map(|l| (l.line.clone(), l.y, l.height))
            .collect();
        for (line, y, h) in lines {
            let top = bounds.top() + y;
            if top + h < visible.top() || top > visible.bottom() {
                continue;
            }
            // Gagal menggambar satu baris tidak fatal.
            let _ = line.paint(
                point(bounds.left(), top),
                lh,
                TextAlign::Left,
                Some(bounds),
                window,
                cx,
            );
        }

        if focus.is_focused(window)
            && let Some(c) = caret
        {
            window.paint_quad(fill(c, theme.accent));
        }

        // Gulir agar kursor terlihat setelah mengetik/bergerak dengan keyboard.
        self.area.update(cx, |a, _| {
            if !std::mem::take(&mut a.reveal_cursor) {
                return;
            }
            let Some(p) = a.position_for(a.cursor_offset()) else {
                return;
            };
            let view = a.scroll.bounds();
            let caret_top = bounds.top() + p.y;
            let caret_bottom = caret_top + lh;
            let mut offset = a.scroll.offset();
            if caret_bottom > view.bottom() {
                offset.y -= caret_bottom - view.bottom() + lh;
            } else if caret_top < view.top() {
                offset.y += view.top() - caret_top + lh;
            } else {
                return;
            }
            offset.y = offset.y.min(px(0.));
            a.scroll.set_offset(offset);
        });
    }
}

impl Render for TextArea {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = Theme::get(cx);
        div()
            .id("text-area-scroll")
            .key_context("TextArea")
            .track_focus(&self.focus_handle)
            .track_scroll(&self.scroll)
            .overflow_y_scroll()
            .size_full()
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::word_left_action))
            .on_action(cx.listener(Self::word_right_action))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::line_start_action))
            .on_action(cx.listener(Self::line_end_action))
            .on_action(cx.listener(Self::select_line_start))
            .on_action(cx.listener(Self::select_line_end))
            .on_action(cx.listener(Self::doc_start))
            .on_action(cx.listener(Self::doc_end))
            .on_action(cx.listener(Self::select_doc_start))
            .on_action(cx.listener(Self::select_doc_end))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::newline))
            .on_action(cx.listener(Self::indent))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(Self::close))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .bg(theme.surface)
            .text_color(theme.text)
            .font_family("Menlo")
            .text_size(px(13.))
            .line_height(px(LINE_HEIGHT))
            .child(
                div()
                    .px_4()
                    .py_3()
                    .child(TextAreaElement { area: cx.entity() }),
            )
    }
}

impl Focusable for TextArea {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::continuation;

    #[test]
    fn list_continuation() {
        assert_eq!(continuation("plain"), "");
        assert_eq!(continuation("    code"), "    ");
        assert_eq!(continuation("- item"), "- ");
        assert_eq!(continuation("  * nested"), "  * ");
        assert_eq!(continuation("- [x] done"), "- [ ] ");
        assert_eq!(continuation("9. nine"), "10. ");
        assert_eq!(continuation("> quote"), "> ");
        assert_eq!(continuation("2024. not a list"), "2025. ");
        assert_eq!(continuation("1.5 version"), "");
    }
}
