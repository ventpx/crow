//! 长按平台主修饰键查看当前焦点的推荐键位，或展开当前区域和 Vim 的分类速查表。

use std::time::{Duration, Instant};

use super::*;
use crate::app::plugins::PluginKey;
use crow_i18n::t;
use crow_keymap::{Action, Binding, Context, Lookup, Module, Os};
use winit::event::{MouseButton, MouseScrollDelta};
use winit::keyboard::{Key, NamedKey};

const HOLD: Duration = Duration::from_millis(500);
const MAX_HINTS: usize = 8;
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
    // 弹层先于速查键或鼠标按键松开时，余下的事件仍属于弹层。
    consumed: [bool; 2],
    pressed: Option<MouseButton>,
}

#[derive(Default)]
enum State {
    #[default]
    Hidden,
    Waiting(Instant),
    Visible {
        rows: Vec<Binding>,
        preferred_width: f32,
        guide: Option<Guide>,
        sections: Vec<Section>,
        links: Vec<Rect>,
        scroll: f32,
        drawn: bool,
    },
}

pub(crate) struct Shortcut {
    pub keys: String,
    pub description: String,
    pub modes: String,
}

pub(crate) struct Section {
    pub title: &'static str,
    pub entries: Vec<Shortcut>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Guide {
    Current,
    Vim,
}

impl Guide {
    pub const ALL: [Self; 2] = [Self::Current, Self::Vim];

    pub fn title(self) -> &'static str {
        match self {
            Self::Current => t!("workspace-shortcut-all"),
            Self::Vim => t!("vim-guide-title"),
        }
    }
}

pub(crate) struct HintLayout {
    pub card: Rect,
    pub header: Rect,
    pub body: Rect,
    pub footer: Rect,
    pub row_h: f32,
    pub sections: Vec<Rect>,
    pub scroll: f32,
    pub max_scroll: f32,
}

impl HintLayout {
    pub fn button(&self, guide: Guide) -> Rect {
        let w = (self.footer.w / 2.0).min(148.0);
        let right = self.footer.right() - if guide == Guide::Current { w } else { 0.0 };
        Rect::new(right - w, self.footer.y, w, self.footer.h)
    }

    fn guide_at(&self, x: f32, y: f32) -> Option<Guide> {
        Guide::ALL
            .into_iter()
            .find(|&g| self.button(g).contains(x, y))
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
            self.input.taps = Default::default();
            let rows = self.recommended_shortcuts();
            let fonts = self.fonts();
            let preferred_width = rows
                .iter()
                .map(|b| {
                    fonts.measure(Font::ui(self.fonts.ui), b.action.title())
                        + fonts.measure(Font::mono(self.fonts.ui_small), &b.label(Os::CURRENT))
                        + 4.0 * ISLAND_MARGIN
                        + 46.0
                })
                .fold(328.0_f32, f32::max);
            self.shortcut_hints.state = State::Visible {
                rows,
                preferred_width,
                guide: None,
                sections: Vec::new(),
                links: Vec::new(),
                scroll: 0.0,
                drawn: false,
            };
            self.update_cursor_icon();
            self.request_redraw();
        }
        None
    }

    pub(crate) fn shortcut_hint_drawn(&mut self, targets: Vec<Rect>) {
        if let State::Visible { drawn, links, .. } = &mut self.shortcut_hints.state {
            *drawn = true;
            *links = targets;
        }
    }

    pub(in crate::app) fn shortcut_links(&self) -> &[Rect] {
        match &self.shortcut_hints.state {
            State::Visible { links, .. } => links,
            _ => &[],
        }
    }

    pub(crate) fn shortcut_hint_rows(&self) -> &[Binding] {
        match &self.shortcut_hints.state {
            State::Visible { rows, .. } => rows,
            _ => &[],
        }
    }

    pub(crate) fn shortcut_guide(&self) -> Option<Guide> {
        match self.shortcut_hints.state {
            State::Visible { guide, .. } => guide,
            _ => None,
        }
    }

    pub(crate) fn shortcut_sections(&self) -> &[Section] {
        match &self.shortcut_hints.state {
            State::Visible { sections, .. } => sections,
            _ => &[],
        }
    }

    pub(crate) fn shortcut_context_title(&self) -> &'static str {
        match self.key_context() {
            Context::Terminal => t!("cmd-when-terminal"),
            Context::Tree => t!("cmd-when-tree"),
            Context::Changes => t!("cmd-when-changes"),
            Context::Panel => t!("cmd-when-panel"),
            Context::Find => t!("cmd-find"),
            Context::Replace => t!("cmd-replace"),
            Context::Markdown => t!("settings-page-markdown"),
            _ if self.focus == Focus::GitPanel => t!("settings-page-git"),
            Context::Editor => t!("cmd-when-editor"),
            _ => t!("cmd-group-general"),
        }
    }

    pub(crate) fn shortcut_hint_layout(&self) -> Option<HintLayout> {
        let State::Visible {
            rows,
            preferred_width,
            guide,
            sections,
            scroll,
            ..
        } = &self.shortcut_hints.state
        else {
            return None;
        };
        let margin = ISLAND_MARGIN * 2.0;
        let bottom = self.layout.status.y - ISLAND_MARGIN;
        let row_h = PICKER_ROW.max(self.fonts.ui + 10.0);
        let bar_h = row_h + 6.0;
        let available = bottom - margin - 2.0 * POPUP_PAD - 2.0 * bar_h;
        let room = self.layout.window.w - 2.0 * margin;
        if room < 2.0 * margin || available < row_h {
            return None;
        }
        let mut blocks = Vec::new();
        let (width, content) = if guide.is_some() {
            let gap = 12.0;
            let width = (room * 0.96).min(1440.0);
            let inner = width - 2.0 * margin;
            let cols = ((inner + gap) / (self.fonts.ui * 21.0 + gap))
                .floor()
                .clamp(1.0, 4.0) as usize;
            let w = (inner + gap) / cols as f32 - gap;
            let mut heights = [0.0_f32; 4];
            // 分组依次放进最短的一列。底部留白和组间距合计一行，跳转时各列仍对齐。
            let vertical_gap = row_h - 8.0;
            for section in sections {
                let col = (0..cols)
                    .min_by(|&a, &b| heights[a].total_cmp(&heights[b]))
                    .unwrap();
                let h = (section.entries.len() + 1) as f32 * row_h + 8.0;
                blocks.push(Rect::new(col as f32 * (w + gap), heights[col], w, h));
                heights[col] += h + vertical_gap;
            }
            let content = heights.into_iter().fold(0.0, f32::max) - vertical_gap;
            (width, content.max(row_h))
        } else {
            (preferred_width.min(room), rows.len() as f32 * row_h)
        };
        let body_h = content.min((available / row_h).floor() * row_h);
        let height = 2.0 * POPUP_PAD + 2.0 * bar_h + body_h;
        let card = if guide.is_some() {
            Rect::new(
                (self.layout.window.w - width) / 2.0,
                (bottom + margin - height) / 2.0,
                width,
                height,
            )
        } else {
            Rect::new(margin, bottom - height, width, height)
        };
        let inner = card.inset(margin, POPUP_PAD);
        let header = Rect::new(inner.x, inner.y, inner.w, bar_h);
        let body = Rect::new(inner.x, header.bottom(), inner.w, body_h);
        let footer = Rect::new(inner.x, body.bottom(), inner.w, bar_h);
        let max_scroll = (content - body_h).max(0.0);
        let scroll = scroll.clamp(0.0, max_scroll);
        for block in &mut blocks {
            block.x += body.x;
            block.y += body.y - scroll;
        }
        Some(HintLayout {
            card,
            header,
            body,
            footer,
            row_h,
            sections: blocks,
            scroll,
            max_scroll,
        })
    }

    fn show_shortcut_guide(&mut self, next: Option<Guide>) {
        if self.shortcut_guide() == next {
            return;
        }
        let content = match next {
            Some(Guide::Vim) => self.vim_shortcuts(),
            Some(Guide::Current) => self.current_shortcuts(),
            None => Vec::new(),
        };
        if let State::Visible {
            guide,
            sections,
            links,
            scroll,
            ..
        } = &mut self.shortcut_hints.state
        {
            *guide = next;
            *sections = content;
            links.clear();
            *scroll = 0.0;
        }
        self.update_cursor_icon();
        self.request_redraw();
    }

    fn scroll_shortcuts(&mut self, layout: &HintLayout, dy: f32) {
        if let State::Visible { scroll, .. } = &mut self.shortcut_hints.state {
            *scroll = (layout.scroll + dy).clamp(0.0, layout.max_scroll);
            self.request_redraw();
        }
    }

    pub(in crate::app) fn shortcut_hint_key(
        &mut self,
        base: &str,
        key: &Key,
        state: ElementState,
        repeat: bool,
    ) -> bool {
        let shortcut = if base.eq_ignore_ascii_case("v") {
            Some(Guide::Vim)
        } else if *key == Key::Named(NamedKey::F1) {
            Some(Guide::Current)
        } else {
            None
        };
        if let Some(guide) = shortcut {
            let consumed = &mut self.shortcut_hints.consumed[guide as usize];
            if *consumed && (repeat || state == ElementState::Released) {
                *consumed = state != ElementState::Released;
                return true;
            }
            *consumed = false;
        }
        if state != ElementState::Pressed
            || !matches!(
                self.shortcut_hints.state,
                State::Visible { drawn: true, .. }
            )
        {
            return false;
        }
        if let Some(guide) = shortcut {
            self.shortcut_hints.consumed[guide as usize] = true;
            self.show_shortcut_guide(Some(guide));
            return true;
        }
        let Key::Named(key) = key else { return false };
        let Some(layout) = self.shortcut_hint_layout() else {
            return false;
        };
        if self.shortcut_guide().is_none() && layout.max_scroll == 0.0 {
            return false;
        }
        let jump = match key {
            NamedKey::Escape | NamedKey::Backspace if self.shortcut_guide().is_some() => {
                self.show_shortcut_guide(None);
                return true;
            }
            NamedKey::ArrowDown => layout.row_h,
            NamedKey::ArrowUp => -layout.row_h,
            NamedKey::PageDown => layout.body.h,
            NamedKey::PageUp => -layout.body.h,
            NamedKey::Home => -layout.max_scroll,
            NamedKey::End => layout.max_scroll,
            _ => return false,
        };
        self.scroll_shortcuts(&layout, jump);
        true
    }

    pub(in crate::app) fn shortcut_hint_pointer(&self, x: f32, y: f32) -> Option<CursorIcon> {
        let layout = self.shortcut_hint_layout()?;
        if !layout.card.contains(x, y) {
            return None;
        }
        Some(
            if layout.guide_at(x, y).is_some()
                || self.shortcut_links().iter().any(|r| r.contains(x, y))
            {
                CursorIcon::Pointer
            } else {
                CursorIcon::Default
            },
        )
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
        if button == MouseButton::Left {
            if let Some(guide) = layout.guide_at(x, y) {
                self.show_shortcut_guide(Some(guide));
            } else if let Some(index) = self.shortcut_links().iter().position(|r| r.contains(x, y))
            {
                self.scroll_shortcuts(&layout, layout.sections[index].y - layout.body.y);
            }
        }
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
        let dy = match delta {
            MouseScrollDelta::LineDelta(_, lines) => -lines * layout.row_h * 3.0,
            MouseScrollDelta::PixelDelta(p) => {
                -(p.y as f32) / self.frame.renderer.as_ref().map_or(1.0, |r| r.scale())
            }
        };
        self.scroll_shortcuts(&layout, dy);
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
            && self.input.pending_chord.is_none()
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
                PreviousTerminal,
                TerminalCopy,
                TerminalPaste,
                PreviousCommand,
                NextCommand,
                CloseTerminal,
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
            Context::Changes => &[
                ChangesShowDiff,
                ChangesOpenSource,
                GitFocusChanges,
                ShowCommit,
                NextDifference,
                PreviousDifference,
            ],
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
                    NewFileInCurrentFolder,
                    CollapseAllFolders,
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
                Cut,
                Replace,
            ],
            Context::Editor if doc.is_some_and(|d| d.edits_text()) => &[
                Find,
                GoToLine,
                GoToSymbol,
                QuickOpen,
                SplitRight,
                Replace,
                GoToDefinition,
            ],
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
        let table = crow_keymap::current();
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

    fn current_shortcuts(&self) -> Vec<Section> {
        use Action::*;

        let mut sections = Vec::<Section>::new();
        let mut seen = std::collections::HashSet::new();
        let mut add = |title, keys, description: &str| {
            if !seen.insert(keys) {
                return;
            }
            let index = sections
                .iter()
                .position(|s| s.title == title)
                .unwrap_or_else(|| {
                    sections.push(Section {
                        title,
                        entries: Vec::new(),
                    });
                    sections.len() - 1
                });
            sections[index].entries.push(Shortcut {
                keys: crow_keymap::keys_label(keys, Os::CURRENT),
                description: description.into(),
                modes: String::new(),
            });
        };
        for b in crow_keymap::current()
            .iter()
            .filter(|b| self.hint_binding_applies(b))
        {
            let action = self.keyboard_action(b.action);
            let title = match action.module() {
                Some(Module::Git) => t!("settings-page-git"),
                Some(Module::Debug) => t!("debug-title"),
                Some(Module::Terminal) => t!("cmd-when-terminal"),
                Some(Module::Remote) => t!("settings-page-remote"),
                Some(Module::Plugins) => t!("cmd-group-plugins"),
                Some(Module::Lsp) => "LSP",
                None if b.when == crow_keymap::When::Markdown => t!("settings-page-markdown"),
                None => match action {
                    Fold | Unfold | ToggleFold | FoldRecursively | UnfoldRecursively | FoldAll
                    | UnfoldAll | FoldLevel1 | FoldLevel2 | FoldLevel3 | FoldLevel4
                    | FoldLevel5 | FoldLevel6 | FoldLevel7 => t!("cmd-fold"),
                    ExpandSelection
                    | ShrinkSelection
                    | SelectLine
                    | AddCursorAbove
                    | AddCursorBelow
                    | AddNextOccurrence
                    | SkipToNextOccurrence
                    | SelectAllOccurrences
                    | RemoveSecondaryCursors
                    | AddCursorsToLineEnds
                    | CursorUndo
                    | CursorRedo
                    | ColumnSelectUp
                    | ColumnSelectDown
                    | ColumnSelectLeft
                    | ColumnSelectRight => t!("settings-group-cursor"),
                    _ => action.group().title(),
                },
            };
            add(title, (b.first, b.second), action.title());
        }
        for row in self.plugin_key_rows().rows.iter() {
            for &(first, second) in &row.keys {
                if first.key.is_mouse() || second.is_some_and(|s| s.key.is_mouse()) {
                    continue;
                }
                let active = match self.plugin_key(first, None) {
                    Some(PluginKey::Chord) => {
                        second.is_some_and(|s| self.plugin_key(s, Some(first)).is_some())
                    }
                    Some(_) => second.is_none(),
                    None => false,
                };
                if active {
                    add(t!("cmd-group-plugins"), (first, second), &row.title);
                }
            }
        }
        let preferred = match self.key_context() {
            Context::Editor if self.focus == Focus::GitPanel => t!("settings-page-git"),
            Context::Changes => t!("settings-page-git"),
            Context::Editor => t!("cmd-group-edit"),
            Context::Panel | Context::Find | Context::Replace => t!("cmd-group-find"),
            _ => self.shortcut_context_title(),
        };
        sections.sort_by_key(|s| (s.title != preferred, std::cmp::Reverse(s.entries.len())));
        sections
    }

    fn hint_binding_applies(&self, binding: &Binding) -> bool {
        if binding.first.key.is_mouse() || binding.second.is_some_and(|s| s.key.is_mouse()) {
            return false;
        }
        if self.focus == Focus::CommitList
            && (self.diff_active() || self.combined_active())
            && let Lookup::Run(actions) = crow_keymap::lookup(
                &crow_keymap::current(),
                binding.first,
                None,
                Context::Editor,
            )
            && let Some(action) = actions.into_iter().find(|a| a.navigates_diff())
        {
            return binding.second.is_none() && binding.action == action;
        }
        let mut lookup = match self.plugin_key(binding.first, None) {
            Some(PluginKey::Chord) => Lookup::Chord,
            Some(_) => return false,
            None => self.lookup_shortcut(binding.first, None),
        };
        if let Some(second) = binding.second {
            if !matches!(lookup, Lookup::Chord)
                || self.plugin_key(second, Some(binding.first)).is_some()
            {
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
        first == Some(self.keyboard_action(binding.action))
    }
}
