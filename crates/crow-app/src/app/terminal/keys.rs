//! 键盘和剪贴板：按键编码、输入法提交的文字、粘贴、复制、全选，滚动和滚动条。

use super::*;
use crow_config::TerminalRightClick;

use crow_keymap::latin;

impl App {
    /// 把字节写给正在看的标签里的程序：回到最新的输出；程序的输出到了下一帧马上能发，不等这一帧
    /// 画完。
    pub(in crate::app) fn terminal_input(&mut self, bytes: Vec<u8>) {
        self.track_terminal_image_input(&bytes);
        let Some(id) = self.terminal.tabs.get(self.terminal.active).map(|t| t.id) else {
            return;
        };
        if bytes.is_empty() {
            return;
        }
        if self
            .terminal
            .held_input
            .as_ref()
            .is_some_and(|h| h.tab == id)
        {
            self.flush_held_terminal_input();
        }
        if !self.terminal.write_input(id, &bytes) {
            return;
        }
        if let Some(tab) = self.terminal.tabs.get_mut(self.terminal.active) {
            tab.typed = true;
            tab.scroll = 0;
            tab.scroll_frac = 0.0;
            tab.jump = None;
        }
        self.request_redraw();
    }

    /// 粘贴到终端（括号粘贴见 [`input::paste`]）。
    ///
    /// 程序没有开启括号粘贴、要粘贴的文字不止一行时先弹出确认框（[`input::paste_needs_confirm`]）。
    ///
    /// 剪贴板里有复制的文件、或者没有文字而有图片时，粘贴的是它们在程序所在位置的路径
    /// （[`App::paste_files_or_image`]）；什么都没有时按空文字粘贴，只有开启了括号粘贴的程序收到
    /// 一次空的粘贴。
    pub(in crate::app) fn terminal_paste(&mut self) {
        let text = self.clipboard_text().unwrap_or_default();
        let Some(tab) = self.terminal.tab().map(|t| (t.id, t.modes, t.cwd.clone())) else {
            return;
        };
        let (id, modes, cwd) = tab;
        if self.paste_files_or_image(id, &cwd, text.is_empty()) {
            return;
        }
        if input::paste_needs_confirm(&text, modes) {
            let message = t!("terminal-paste-confirm", count = text.lines().count());
            if self.window.handle.is_some() {
                // 没有弹出时不粘贴，并说明原因。
                let detail = paste_preview(&text);
                self.show_confirm(&message, &detail, t!("cmd-paste"), move |ok| {
                    ok.then(|| UserEvent::TerminalPaste(id, text.clone()))
                });
                return;
            }
        }
        self.confirmed_terminal_paste(id, text);
    }

    /// 把 `text` 粘贴到标签 `id`；该标签已不是当前标签（确认期间切换或关闭了）时不粘贴。
    pub(crate) fn confirmed_terminal_paste(&mut self, id: u16, text: String) {
        let Some(modes) = self.terminal.tab().filter(|t| t.id == id).map(|t| t.modes) else {
            return;
        };
        let mut bytes = Vec::new();
        input::paste(&text, modes, &mut bytes);
        self.terminal_input(bytes);
    }

    /// 复制选区；`clear` 为真时复制后清除选区。
    ///
    /// 没有选区时什么也不做；选区里有还没取回的历史行时先要，回来再复制。
    pub(in crate::app) fn terminal_copy(&mut self, clear: bool) {
        let t = &mut self.terminal;
        let Some(tab) = t.tabs.get_mut(t.active) else {
            return;
        };
        match tab.selected_text() {
            Ok(Some(text)) => {
                if clear {
                    tab.selection = None;
                }
                self.set_clipboard(text, false);
                self.routine_status(crow_i18n::t!("terminal-selection-copied"));
            }
            Ok(None) => {}
            Err(range) => {
                let id = tab.id;
                tab.clear_after_copy |= clear;
                if !t.waiting(id, Request::Copy) {
                    t.request(id, range, Request::Copy);
                }
            }
        }
        self.request_redraw();
    }

    /// 右键单击终端是否复制或粘贴、而不弹出菜单：设置为「复制或粘贴」且没有按住 `⌥`（Alt）。
    pub(in crate::app) fn terminal_right_click_edits(&self) -> bool {
        self.config.terminal_right_click == Some(TerminalRightClick::CopyOrPaste)
            && !self.pointer.modifiers.alt_key()
    }

    /// 右键单击终端（设置为「复制或粘贴」时）：有所选内容时复制并取消选择，否则粘贴。
    ///
    /// 开启了选中时复制（`terminal.copyOnSelect`）时，所选内容已经复制过，直接粘贴。
    pub(in crate::app) fn terminal_right_click(&mut self) {
        let selected = self
            .terminal
            .tab()
            .is_some_and(|t| t.selection_range().is_some());
        if selected && self.config.terminal_copy_on_select != Some(true) {
            self.terminal_copy(true);
        } else {
            self.terminal_paste();
        }
    }

    /// 选中全部（⌘A）：回滚缓冲加屏幕。
    pub(in crate::app) fn terminal_select_all(&mut self) {
        if let Some(tab) = self.terminal.tab_mut() {
            tab.select_all();
            self.request_redraw();
        }
    }

    /// 输入法提交的文字。
    pub(in crate::app) fn terminal_commit(&mut self, text: &str) {
        self.clear_terminal_selection();
        self.terminal_input(text.as_bytes().to_vec());
    }

    /// 清除当前标签的选区。
    fn clear_terminal_selection(&mut self) {
        if let Some(tab) = self.terminal.tab_mut() {
            tab.selection = None;
        }
    }

    /// 滚动条的（轨道，往下滚过的高度，内容高度），绘制、点击和拖动共用。
    ///
    /// 轨道是内容区域加右边的留白；内容按显示行算，最新的一屏在最下面。
    pub(crate) fn terminal_scrollbar(&self) -> Option<(Rect, f32, f32)> {
        let card = self.terminal_content_card();
        self.terminal_scrollbar_in(card, self.terminal_grid_view(card).1)
    }

    pub(crate) fn terminal_scrollbar_in(&self, card: Rect, view: Rect) -> Option<(Rect, f32, f32)> {
        let tab = self.terminal.tab()?;
        let lh = self.fonts.terminal_line_height;
        let track = Rect::new(view.x, view.y, card.right() - view.x, view.h);
        let (position, limit) = tab.scroll_position();
        let max = limit as f32 * lh;
        Some((track, max - position as f32 * lh, max + track.h))
    }

    /// 拖着滚动条的滑块：滑块上边跟着鼠标（`grab` 是按下点到滑块上边的距离）。
    pub(in crate::app) fn drag_terminal_scrollbar(&mut self, y: f32, grab: f32) {
        let Some((track, _, content)) = self.terminal_scrollbar() else {
            return;
        };
        let Some(thumb) = crow_layout::scrollbar_thumb(track, 0.0, content) else {
            return;
        };
        let max = content - track.h;
        let top = crow_layout::scroll_for_thumb(track.y, track.h, thumb.h, y, grab, max);
        let lh = self.fonts.terminal_line_height;
        if let Some(tab) = self.terminal.tab_mut() {
            tab.set_scroll_position(f64::from((max - top) / lh));
        }
        self.fetch_terminal_history();
        self.request_redraw();
    }

    /// ⌘K：清掉屏幕和回滚缓冲，提示符留在第一行。
    pub(in crate::app) fn clear_terminal(&mut self) {
        let Some(id) = self.terminal.tab().map(|tab| tab.id) else {
            return;
        };
        if let Some(client) = &self.terminal.client {
            client.send(&ToHelper::Clear { tab: id });
        }
        // 输出清掉后，从中得到的报错标记一并清除。
        self.forget_run_problems(id);
    }

    /// 往上（`lines` 为正）或往下翻回滚缓冲。
    pub(in crate::app) fn scroll_terminal(&mut self, lines: isize) {
        let Some(tab) = self.terminal.tab_mut() else {
            return;
        };
        tab.scroll = tab.scroll.saturating_add_signed(lines);
        tab.scroll_frac = 0.0;
        tab.clamp_scroll();
        self.fetch_terminal_history();
        self.request_redraw();
    }

    /// 等松键才发送单独的 Shift+Tab，以免调整大小时触发终端程序的反向制表。
    pub(in crate::app) fn finish_terminal_resize(&mut self) {
        self.terminal.key_resize = None;
        if let Some((id, bytes)) = self.input.terminal_resize.take()
            && !bytes.is_empty()
            && self.focus == Focus::Terminal
            && self.terminal.tab().is_some_and(|tab| tab.id == id)
        {
            self.terminal_input(bytes);
        }
    }

    pub(in crate::app) fn release_terminal_resize_key(&mut self, key: &Key) {
        if matches!(key, Key::Named(NamedKey::Tab | NamedKey::Shift)) {
            self.finish_terminal_resize();
        } else if self
            .input
            .resize_arrow
            .is_some_and(|arrow| *key == Key::Named(arrow))
        {
            self.terminal.key_resize = None;
            self.input.resize_arrow = None;
        }
    }

    pub(in crate::app) fn terminal_resize_key(&mut self, key: &Key, repeat: bool) -> bool {
        const STEP: f32 = 1.0;
        if !repeat {
            self.input.resize_arrow = None;
        } else if self.input.terminal_resize.is_none()
            && self
                .input
                .resize_arrow
                .is_some_and(|arrow| *key == Key::Named(arrow))
        {
            return true;
        }
        let shift = self.pointer.modifiers == winit::keyboard::ModifiersState::SHIFT;
        if shift && *key == Key::Named(NamedKey::Tab) {
            if repeat {
                return self.input.terminal_resize.is_some();
            }
            let Some(tab) = self.terminal.tab() else {
                return false;
            };
            if tab.pane_count() == 1
                && !self
                    .terminal_group_splits()
                    .iter()
                    .any(|&(_, _, a, b)| a == self.terminal.group_at || b == self.terminal.group_at)
            {
                return false;
            }
            let mut bytes = Vec::new();
            input::encode(
                TermKey::Tab,
                self.terminal_mods(),
                tab.modes,
                tab.keyboard,
                &mut bytes,
            );
            self.input.terminal_resize = Some((tab.id, bytes));
            return true;
        }
        let Some((id, bytes)) = &mut self.input.terminal_resize else {
            return false;
        };
        let direction = match key {
            Key::Named(NamedKey::ArrowLeft) => Some((false, -STEP)),
            Key::Named(NamedKey::ArrowRight) => Some((false, STEP)),
            Key::Named(NamedKey::ArrowUp) => Some((true, -STEP)),
            Key::Named(NamedKey::ArrowDown) => Some((true, STEP)),
            _ => None,
        };
        if let (Key::Named(arrow), Some((column, delta))) = (key, direction)
            && shift
            && self.terminal.tab().is_some_and(|tab| tab.id == *id)
        {
            // 长按由绘制帧驱动，系统自动重复不再叠加位移。
            if repeat {
                return true;
            }
            self.input.resize_arrow = Some(*arrow);
            bytes.clear();
            self.resize_terminal_by(column, delta);
            return true;
        }
        self.finish_terminal_resize();
        false
    }

    /// 焦点在终端时的按键（快捷键已经先处理过）。
    pub(in crate::app) fn on_key_terminal(&mut self, event: &KeyEvent) {
        if event.state != ElementState::Pressed {
            return;
        }
        if !matches!(
            event.logical_key,
            Key::Named(
                NamedKey::Shift
                    | NamedKey::Control
                    | NamedKey::Alt
                    | NamedKey::Super
                    | NamedKey::Meta
            )
        ) && self.terminal_error_key(event.logical_key == Key::Named(NamedKey::Enter))
        {
            return;
        }
        if self.terminal_resize_key(&event.logical_key, event.repeat) {
            return;
        }
        let Some(tab) = self.terminal.tab() else {
            return;
        };
        // shell 退出、伪终端断开（或者辅助进程退出）以后按 ↩ 重新开始。
        if tab.ended.is_some() || self.terminal.crashed {
            if event.logical_key == Key::Named(NamedKey::Enter) {
                self.request_terminal_restart();
            }
            return;
        }
        // Shift+PageUp/PageDown 翻回滚缓冲；备用屏上没有回滚缓冲，交给程序。
        let page = tab.grid_rows().saturating_sub(1).max(1) as isize;
        if self.pointer.modifiers == winit::keyboard::ModifiersState::SHIFT
            && self.terminal_scroll_keys()
        {
            match event.logical_key {
                Key::Named(NamedKey::PageUp) => return self.scroll_terminal(page),
                Key::Named(NamedKey::PageDown) => return self.scroll_terminal(-page),
                _ => {}
            }
        }
        let (modes, keyboard) = (tab.modes, tab.keyboard);
        let ctrl_v = self.pointer.modifiers == winit::keyboard::ModifiersState::CONTROL
            && matches!(event.key_without_modifiers(), Key::Character(c)
                if c.chars().next().is_some_and(|c| latin(c, event.physical_key) == 'v'));
        if ctrl_v && self.ctrl_v_uploads() {
            return;
        }
        if let Some(bytes) = self.encode_terminal_key(event, modes, keyboard) {
            // 输入文字时清除选区，否则 ⌘C 会复制旧内容；方向键和快捷键保留选区。
            let mods = self.terminal_mods();
            let typed = event.text.as_deref().is_some_and(|text| {
                !text.chars().any(char::is_control)
                    && !mods.ctrl
                    && !mods.alt
                    && !self.pointer.modifiers.super_key()
            });
            if typed {
                self.clear_terminal_selection();
            }
            self.terminal_input(bytes);
        }
    }

    /// 在正在看的标签里按了 ⌃V：标签在远端主机上、本机剪贴板里有复制的文件或只有图片时，传到
    /// 那台主机再粘贴路径（见 [`App::paste_files_or_image`]），返回 `true`，不再把 ⌃V 发给程序。
    ///
    /// 用 ⌃V 粘贴图片的程序读的是远端的剪贴板，按了也读不到本机的截图；这里让这个习惯的键仍然
    /// 可用。只在有程序运行（[`TermTab::busy`]）、在主屏上、开启了括号粘贴时这样做：shell 的
    /// 提示符下 ⌃V 是逐字输入下一个键，备用屏上的 vim 是列选择，这些时候仍然发给程序。
    pub(in crate::app) fn ctrl_v_uploads(&mut self) -> bool {
        let Some(tab) = self.terminal.tab() else {
            return false;
        };
        let (id, cwd, modes) = (tab.id, tab.cwd.clone(), tab.modes);
        let ready = tab.busy().is_some()
            && modes.has(Modes::BRACKETED_PASTE)
            && !modes.has(Modes::ALT_SCREEN)
            && crow_backend::is_remote(&bytes_path(&cwd));
        if !ready {
            return false;
        }
        let empty = self.clipboard_text().is_none_or(|text| text.is_empty());
        self.paste_files_or_image(id, &cwd, empty)
    }

    /// 返回编码终端按键和鼠标上报时使用的修饰键。
    ///
    /// Alt 是否视为 Meta 按平台区分：
    /// - macOS：⌥ 参与输入字符（如 ⌥e 输入重音符），视为 Meta 的一侧由
    ///   `terminal.optionAsMeta` 指定。
    /// - 其他平台：Alt 不参与输入字符，一律视为 Meta；winit 在这些平台上不报告左右 Alt 的状态。
    ///   `AltGr` 不计入 Alt，按其输入的字符发送。
    pub(super) fn terminal_mods(&self) -> Mods {
        let m = self.pointer.modifiers;
        let meta = m.alt_key()
            && (!cfg!(target_os = "macos")
                || match self.config.option_as_meta.unwrap_or(OptionAsMeta::Left) {
                    OptionAsMeta::Left => self.pointer.option_side.0,
                    OptionAsMeta::Right => self.pointer.option_side.1,
                    OptionAsMeta::Both => true,
                    OptionAsMeta::None => false,
                });
        Mods {
            shift: m.shift_key(),
            alt: meta,
            ctrl: m.control_key(),
        }
    }

    /// 把一次按键编码成写给终端的字节；这个键在终端里没有意义时返回 `None`。
    fn encode_terminal_key(&self, event: &KeyEvent, modes: Modes, keyboard: u8) -> Option<Vec<u8>> {
        let m = self.pointer.modifiers;
        let option = m.alt_key();
        let mods = self.terminal_mods();

        // 文本框的按键约定只用于主屏上的行编辑：⌘← ⌘→ 到行首行尾，⌘⌫ 删到行首，⌥← ⌥→ 按词
        // 移动。备用屏上的程序和启用了键盘协议的程序自行解释这些键，按修饰键原样编码。
        let editing = !modes.has(Modes::ALT_SCREEN) && keyboard == 0;
        // 其余带 ⌘ 的组合不是快捷键就不发。
        if cfg!(target_os = "macos") && m.super_key() {
            return match &event.logical_key {
                Key::Named(NamedKey::ArrowLeft) if editing => Some(vec![0x01]),
                Key::Named(NamedKey::ArrowRight) if editing => Some(vec![0x05]),
                Key::Named(NamedKey::Backspace) if editing => Some(vec![0x15]),
                _ => None,
            };
        }
        if option && !mods.ctrl && editing {
            match &event.logical_key {
                Key::Named(NamedKey::ArrowLeft) => return Some(b"\x1bb".to_vec()),
                Key::Named(NamedKey::ArrowRight) => return Some(b"\x1bf".to_vec()),
                Key::Named(NamedKey::Backspace) => return Some(b"\x1b\x7f".to_vec()),
                _ => {}
            }
        }

        let key = match &event.logical_key {
            Key::Named(named) => match named {
                NamedKey::Enter => TermKey::Enter,
                NamedKey::Tab => TermKey::Tab,
                NamedKey::Backspace => TermKey::Backspace,
                NamedKey::Escape => TermKey::Escape,
                NamedKey::ArrowUp => TermKey::Up,
                NamedKey::ArrowDown => TermKey::Down,
                NamedKey::ArrowLeft => TermKey::Left,
                NamedKey::ArrowRight => TermKey::Right,
                NamedKey::Home => TermKey::Home,
                NamedKey::End => TermKey::End,
                NamedKey::PageUp => TermKey::PageUp,
                NamedKey::PageDown => TermKey::PageDown,
                NamedKey::Insert => TermKey::Insert,
                NamedKey::Delete => TermKey::Delete,
                NamedKey::Space if mods.ctrl || mods.alt => TermKey::Char(' '),
                NamedKey::Space => TermKey::Text(" "),
                NamedKey::F1 => TermKey::F(1),
                NamedKey::F2 => TermKey::F(2),
                NamedKey::F3 => TermKey::F(3),
                NamedKey::F4 => TermKey::F(4),
                NamedKey::F5 => TermKey::F(5),
                NamedKey::F6 => TermKey::F(6),
                NamedKey::F7 => TermKey::F(7),
                NamedKey::F8 => TermKey::F(8),
                NamedKey::F9 => TermKey::F(9),
                NamedKey::F10 => TermKey::F(10),
                NamedKey::F11 => TermKey::F(11),
                NamedKey::F12 => TermKey::F(12),
                _ => return None,
            },
            _ if mods.ctrl || mods.alt => {
                // ⌃、Meta 要的是键上的字符：⌥ 已经把它变成了别的字（⌥b 是 ∫），用不含修饰键的
                // 那个，再补上 ⇧。
                let Key::Character(base) = event.key_without_modifiers() else {
                    return None;
                };
                let c = latin(base.chars().next()?, event.physical_key);
                // 键盘协议要求发送未加 ⇧ 的键码，⇧ 记在修饰位里。
                let c = if mods.shift && keyboard == 0 {
                    shifted(c)
                } else {
                    c
                };
                TermKey::Char(c)
            }
            _ => {
                let text = event.text.as_deref()?;
                if text.chars().any(char::is_control) {
                    return None;
                }
                let mut bytes = Vec::new();
                input::encode(TermKey::Text(text), mods, modes, keyboard, &mut bytes);
                return Some(bytes);
            }
        };
        let mut bytes = Vec::new();
        input::encode(key, mods, modes, keyboard, &mut bytes).then_some(bytes)
    }
}

/// ⇧ 加上键上的字符（美式键盘的排法）：Meta 组合要发 `ESC !` 这样的字符时用。
fn shifted(c: char) -> char {
    const PAIRS: [(char, char); 21] = [
        ('1', '!'),
        ('2', '@'),
        ('3', '#'),
        ('4', '$'),
        ('5', '%'),
        ('6', '^'),
        ('7', '&'),
        ('8', '*'),
        ('9', '('),
        ('0', ')'),
        ('-', '_'),
        ('=', '+'),
        ('[', '{'),
        (']', '}'),
        ('\\', '|'),
        (';', ':'),
        ('\'', '"'),
        (',', '<'),
        ('.', '>'),
        ('/', '?'),
        ('`', '~'),
    ];
    if c.is_ascii_lowercase() {
        return c.to_ascii_uppercase();
    }
    PAIRS
        .iter()
        .find(|&&(from, _)| from == c)
        .map_or(c, |&(_, to)| to)
}

fn paste_preview(text: &str) -> String {
    use crate::app::lifecycle::alert::preview_line;
    let mut lines = text.lines();
    let mut detail = t!("terminal-paste-confirm-detail").to_owned();
    detail.push('\n');
    for line in lines.by_ref().take(4) {
        detail.push('\n');
        detail.push_str(&preview_line(line, 64));
    }
    if lines.next().is_some() {
        detail.push_str("\n…");
    }
    detail
}

#[test]
fn interaction_paste_preview_is_bounded_and_visible() {
    let details = paste_preview("echo one\nnext\x1b[1m\u{202e}\nabc\n第四行\nhidden");
    assert!(details.contains("echo one") && details.contains("第四行"));
    assert!(!details.contains(['\x1b', '\u{202e}']) && !details.contains("hidden"));
    assert!(details.ends_with('…'));
    assert!(paste_preview(&"长".repeat(10000)).chars().count() < 300);
}
