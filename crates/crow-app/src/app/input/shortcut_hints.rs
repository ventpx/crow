//! 长按平台主修饰键查看当前焦点的推荐键位，或进入 Vim 速查。

use std::time::{Duration, Instant};

use super::super::vim::reference::VimReference;
use super::*;
use crate::keymap::{self, Action, Binding, Context, Lookup};
use winit::event::{MouseButton, MouseScrollDelta};
use winit::keyboard::{Key, NamedKey};

const HOLD: Duration = Duration::from_millis(500);
const MAX_HINTS: usize = 6;
pub(in crate::app) const PRIMARY: ModifiersState = if cfg!(target_os = "macos") {
    ModifiersState::SUPER
} else {
    ModifiersState::CONTROL
};
pub(in crate::app) const PRIMARY_KEY: NamedKey = if cfg!(target_os = "macos") {
    NamedKey::Super
} else {
    NamedKey::Control
};

#[derive(Default)]
pub(in crate::app) struct ShortcutHints {
    state: State,
    // 弹层先于 V 或鼠标按键松开时，余下的事件仍属于弹层。
    consumed_v: bool,
    pressed: Option<MouseButton>,
}

#[derive(Default)]
enum State {
    #[default]
    Hidden,
    Waiting(Instant),
    Visible {
        rows: Vec<Binding>,
        vim: Option<VimReference>,
        drawn: bool,
    },
}

pub(crate) struct HintLayout {
    pub card: Rect,
    pub header: Rect,
    pub body: Rect,
    pub footer: Rect,
    pub row_h: f32,
}

impl HintLayout {
    pub fn row(&self, index: usize, scroll: f32) -> Rect {
        Rect::new(
            self.body.x,
            self.body.y + index as f32 * self.row_h - scroll,
            self.body.w,
            self.row_h,
        )
    }
}

impl App {
    pub(in crate::app) fn shortcut_hint_modifiers(&mut self, state: ModifiersState) {
        if state != PRIMARY {
            self.dismiss_shortcut_hints();
        } else if self.pointer.modifiers.is_empty() && self.can_show_shortcut_hints() {
            self.shortcut_hints.state = State::Waiting(Instant::now() + HOLD);
        }
    }

    pub(in crate::app) fn dismiss_shortcut_hints(&mut self) {
        if matches!(
            std::mem::take(&mut self.shortcut_hints.state),
            State::Visible { .. }
        ) {
            self.update_cursor_icon();
            self.request_redraw();
        }
    }

    pub(in crate::app) fn shortcut_hint_tick(&mut self, now: Instant) -> Option<Instant> {
        let State::Waiting(due) = self.shortcut_hints.state else {
            return None;
        };
        if now < due {
            return Some(due);
        }
        self.shortcut_hints.state = State::Hidden;
        if self.can_show_shortcut_hints() {
            self.taps = Default::default();
            self.shortcut_hints.state = State::Visible {
                rows: self.recommended_shortcuts(),
                vim: None,
                drawn: false,
            };
            self.update_cursor_icon();
            self.request_redraw();
        }
        None
    }

    pub(crate) fn shortcut_hint_drawn(&mut self) {
        if let State::Visible { drawn, .. } = &mut self.shortcut_hints.state {
            *drawn = true;
        }
    }

    pub(crate) fn shortcut_hint_rows(&self) -> &[Binding] {
        match &self.shortcut_hints.state {
            State::Visible { rows, .. } => rows,
            _ => &[],
        }
    }

    pub(crate) fn vim_reference(&self) -> Option<&VimReference> {
        match &self.shortcut_hints.state {
            State::Visible { vim, .. } => vim.as_ref(),
            _ => None,
        }
    }

    pub(crate) fn shortcut_hint_layout(&self) -> Option<HintLayout> {
        let State::Visible { rows, vim, .. } = &self.shortcut_hints.state else {
            return None;
        };
        let margin = ISLAND_MARGIN * 2.0;
        let bottom = self.layout.status.y - ISLAND_MARGIN;
        let bar_h = PICKER_ROW.max(self.fonts.ui + 8.0);
        let row_h = if vim.as_ref().is_some_and(|v| v.group.is_some()) {
            (self.fonts.ui + self.fonts.ui_small + 10.0).max(38.0)
        } else {
            bar_h
        };
        let count = vim.as_ref().map_or(rows.len(), |v| {
            if v.group.is_some() {
                v.len().min(11)
            } else {
                v.len()
            }
        });
        let width = if vim.is_some() { 500.0_f32 } else { 316.0 };
        let width = width.min(self.layout.window.w - margin * 2.0);
        let available = bottom - margin - 2.0 * POPUP_PAD - 2.0 * bar_h;
        if width < 2.0 * margin || available < row_h {
            return None;
        }
        let body_h = count.min((available / row_h) as usize) as f32 * row_h;
        let height = 2.0 * POPUP_PAD + 2.0 * bar_h + body_h;
        let card = Rect::new(margin, bottom - height, width, height);
        let inner = card.inset(margin, POPUP_PAD);
        let header = Rect::new(inner.x, inner.y, inner.w, bar_h);
        let body = Rect::new(inner.x, header.bottom(), inner.w, body_h);
        let footer = Rect::new(inner.x, body.bottom(), inner.w, bar_h);
        Some(HintLayout {
            card,
            header,
            body,
            footer,
            row_h,
        })
    }

    fn open_vim_reference(&mut self) {
        let reference = VimReference::new(self);
        if let State::Visible { vim, .. } = &mut self.shortcut_hints.state {
            *vim = Some(reference);
        }
        self.update_cursor_icon();
        self.request_redraw();
    }

    pub(in crate::app) fn shortcut_hint_key(
        &mut self,
        base: &str,
        key: &Key,
        state: ElementState,
        repeat: bool,
    ) -> bool {
        if base.eq_ignore_ascii_case("v") {
            if self.shortcut_hints.consumed_v && (repeat || state == ElementState::Released) {
                self.shortcut_hints.consumed_v = state != ElementState::Released;
                return true;
            }
            self.shortcut_hints.consumed_v = false;
        }
        if state != ElementState::Pressed
            || !matches!(
                self.shortcut_hints.state,
                State::Visible { drawn: true, .. }
            )
        {
            return false;
        }
        if base.eq_ignore_ascii_case("v") {
            self.shortcut_hints.consumed_v = true;
            if self.vim_reference().is_none() {
                self.open_vim_reference();
            }
            return true;
        }
        let Key::Named(key) = key else { return false };
        let Some(layout) = self.shortcut_hint_layout() else {
            return false;
        };
        let State::Visible { vim: Some(v), .. } = &mut self.shortcut_hints.state else {
            return false;
        };
        if !v.key(*key, layout.row_h, layout.body.h) {
            return false;
        }
        self.update_cursor_icon();
        self.request_redraw();
        true
    }

    pub(in crate::app) fn shortcut_hint_pointer(&self, x: f32, y: f32) -> Option<CursorIcon> {
        let layout = self.shortcut_hint_layout()?;
        if !layout.card.contains(x, y) {
            return None;
        }
        let clickable = match self.vim_reference() {
            Some(v) if v.group.is_none() => layout.body.contains(x, y),
            _ => layout.footer.contains(x, y),
        };
        Some(if clickable {
            CursorIcon::Pointer
        } else {
            CursorIcon::Default
        })
    }

    pub(in crate::app) fn shortcut_hint_click(&mut self, button: MouseButton) -> bool {
        let (x, y) = self.pointer.mouse;
        self.shortcut_hints.pressed = None;
        if !matches!(
            self.shortcut_hints.state,
            State::Visible { drawn: true, .. }
        ) {
            return false;
        }
        let Some(layout) = self
            .shortcut_hint_layout()
            .filter(|l| l.card.contains(x, y))
        else {
            return false;
        };
        self.shortcut_hints.pressed = Some(button);
        if button != MouseButton::Left {
            return true;
        }
        let State::Visible { vim, .. } = &mut self.shortcut_hints.state else {
            return false;
        };
        if let Some(v) = vim {
            if v.group.is_none() && layout.body.contains(x, y) {
                let index = ((y - layout.body.y + v.offset(layout.row_h, layout.body.h))
                    / layout.row_h) as usize;
                v.open_group(index);
            } else if layout.footer.contains(x, y) && v.group.is_some() {
                v.back();
            }
        } else if layout.footer.contains(x, y) {
            self.open_vim_reference();
        }
        self.update_cursor_icon();
        self.request_redraw();
        true
    }

    pub(in crate::app) fn shortcut_hint_mouse_up(&mut self, button: MouseButton) -> bool {
        if self.shortcut_hints.pressed != Some(button) {
            return false;
        }
        self.shortcut_hints.pressed = None;
        true
    }

    pub(in crate::app) fn shortcut_hint_wheel(&mut self, delta: MouseScrollDelta) -> bool {
        let (x, y) = self.pointer.mouse;
        let Some(layout) = self
            .shortcut_hint_layout()
            .filter(|l| l.card.contains(x, y))
        else {
            return false;
        };
        if let State::Visible { vim: Some(v), .. } = &mut self.shortcut_hints.state {
            let dy = match delta {
                MouseScrollDelta::LineDelta(_, lines) => -lines * layout.row_h * 3.0,
                MouseScrollDelta::PixelDelta(p) => {
                    -(p.y as f32) / self.frame.renderer.as_ref().map_or(1.0, |r| r.scale())
                }
            };
            v.scroll_by(dy, layout.row_h, layout.body.h);
            self.request_redraw();
        }
        true
    }
    fn can_show_shortcut_hints(&self) -> bool {
        self.window.focused
            && !self.unseen()
            && !self.overlays.picker.open
            && !self.settings.open
            && self.overlays.alert.is_none()
            && self.overlays.context_menu.is_none()
            && self.overlays.form_dialog.is_none()
            && self.preview.markdown.diagram.is_none()
            && self.tab_switch.list.is_none()
            && self.pending_chord.is_none()
            && self.pointer.drag == Drag::None
            && self.ime.preedit.is_empty()
            && self.ime.field_preedit.is_empty()
    }

    fn recommended_shortcuts(&self) -> Vec<Binding> {
        use Action::*;
        let doc = self.editor.active();
        let context: &[Action] = match self.key_context() {
            Context::Terminal => &[
                FindInTerminal,
                NewTerminal,
                SplitTerminal,
                NextTerminal,
                PreviousCommand,
                ToggleTerminal,
            ],
            Context::Find => &[
                FindNext,
                FindPrevious,
                ToggleCase,
                ToggleWord,
                ToggleRegex,
                SelectAllMatches,
            ],
            Context::Replace => &[
                ReplaceOne,
                ReplaceAll,
                FindNext,
                FindPrevious,
                ToggleCase,
                ToggleRegex,
            ],
            Context::Panel => &[
                NextResult,
                PreviousResult,
                ToggleCase,
                ToggleWord,
                ToggleRegex,
            ],
            Context::Changes => &[ChangesShowDiff, ChangesOpenSource, ShowCommit],
            Context::Tree
                if self
                    .editor
                    .workspace
                    .as_ref()
                    .is_some_and(|w| w.current_path().is_some()) =>
            {
                &[
                    OpenSelected,
                    PreviewSelected,
                    RenameFile,
                    CopyPath,
                    FindInFolder,
                    FindInFiles,
                ]
            }
            Context::Tree => &[OpenFolder, NewFile, OpenFile, FindInFiles],
            _ if self.focus == Focus::GitPanel => &[Find, Copy, GitGoToRevision],
            Context::Editor if self.diff_active() || self.combined_active() => &[
                NextDifference,
                PreviousDifference,
                NextDiffFile,
                PreviousDiffFile,
            ],
            Context::Editor if doc.is_none() => &[OpenFile, OpenFolder, NewFile, OpenRecent],
            Context::Markdown => &[
                MarkdownBold,
                MarkdownItalic,
                MarkdownLink,
                MarkdownCode,
                TogglePreview,
                Find,
            ],
            Context::Editor if doc.is_some_and(|d| d.edits_text() && !d.selection.is_empty()) => &[
                Copy,
                AddNextOccurrence,
                SelectAllOccurrences,
                Find,
                CompareWithClipboard,
            ],
            Context::Editor if doc.is_some_and(|d| d.edits_text()) => {
                &[Find, GoToLine, GoToSymbol, QuickOpen, SplitRight]
            }
            _ => &[],
        };
        let common = [
            QuickOpen,
            ShowCommands,
            OpenFile,
            NewFile,
            KeyboardShortcuts,
            Settings,
        ];
        let save = (self.focus == Focus::Editor
            && doc.is_some_and(|d| d.is_dirty() && d.text_editable()))
        .then_some(&Save);
        let recent = self.history.commands.iter().filter(|a| context.contains(a));
        let table = keymap::current();
        let mut rows = Vec::<Binding>::with_capacity(MAX_HINTS);
        for &action in save.into_iter().chain(recent).chain(context).chain(&common) {
            if rows.iter().any(|b| b.action == action) || !self.action_available(action) {
                continue;
            }
            if let Some(binding) = table
                .iter()
                .find(|b| b.action == action && self.hint_binding_applies(b))
            {
                rows.push(*binding);
                if rows.len() == MAX_HINTS {
                    break;
                }
            }
        }
        rows
    }

    fn hint_binding_applies(&self, binding: &Binding) -> bool {
        if binding.first.key.is_mouse() || binding.second.is_some_and(|s| s.key.is_mouse()) {
            return false;
        }
        let mut lookup = self.lookup_shortcut(binding.first, None);
        if let Some(second) = binding.second {
            if !matches!(lookup, Lookup::Chord) {
                return false;
            }
            lookup = self.lookup_shortcut(second, Some(binding.first));
        }
        let Lookup::Run(actions) = lookup else {
            return false;
        };
        let first = actions
            .into_iter()
            .map(|a| self.keyboard_action(a))
            .find(|&a| self.action_available(a));
        first == Some(binding.action)
    }
}
