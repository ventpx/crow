//! 从 Vim 解析器和当前映射生成可浏览的速查目录，保留同键在不同模式下的含义。

mod labels;

use super::workspace::{list_shortcuts, tree_shortcuts};
use crate::app::App;
use crow_i18n::t;
use crow_vim::command::{Arg, ENTRIES, Entry, Force, Kind, Mode, Modes, Shorthand, Support};
use crow_vim::{Action, Mapped, Motion, notation};
use winit::keyboard::NamedKey;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    Input,
    Move,
    Edit,
    Copy,
    Select,
    Search,
    History,
    View,
    Window,
    Prompt,
    Lists,
    Tree,
    Custom,
}
impl Group {
    const ALL: [Self; 13] = [
        Self::Input,
        Self::Move,
        Self::Edit,
        Self::Copy,
        Self::Select,
        Self::Search,
        Self::History,
        Self::View,
        Self::Window,
        Self::Prompt,
        Self::Lists,
        Self::Tree,
        Self::Custom,
    ];
    fn title(self) -> &'static str {
        match self {
            Self::Input => t!("vim-guide-group-input"),
            Self::Move => t!("vim-guide-group-move"),
            Self::Edit => t!("vim-guide-group-edit"),
            Self::Copy => t!("vim-guide-group-copy"),
            Self::Select => t!("vim-guide-group-select"),
            Self::Search => t!("vim-guide-group-search"),
            Self::History => t!("vim-guide-group-history"),
            Self::View => t!("vim-guide-group-view"),
            Self::Prompt => t!("vim-guide-group-prompt"),
            Self::Window => t!("vim-guide-group-window"),
            Self::Lists => t!("vim-guide-group-lists"),
            Self::Tree => t!("vim-guide-group-tree"),
            Self::Custom => t!("vim-guide-group-custom"),
        }
    }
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

pub(crate) struct VimReference {
    pub sections: Vec<Section>,
    pub group: Option<usize>,
    pub selected: usize,
    scroll: f32,
    index_scroll: f32,
}

impl VimReference {
    pub(in crate::app) fn new(app: &App) -> Self {
        let mut sections: Vec<_> = Group::ALL
            .into_iter()
            .map(|g| Section {
                title: g.title(),
                entries: Vec::new(),
            })
            .collect();
        let mut push = |group: Group, keys: String, description: String, modes: Modes| {
            sections[group as usize].entries.push(Shortcut {
                keys,
                description,
                modes: mode_label(modes),
            });
        };
        for entry in ENTRIES
            .iter()
            .filter(|entry| entry.support == Support::Supported)
        {
            let keys = key_label(entry.keys);
            if entry.kind == Kind::Surround && entry.modes.contains(Mode::OperatorPending) {
                let range = t!("vim-guide-motion");
                let symbol = t!("vim-guide-delimiter");
                for (keys, title) in [
                    (format!("ys ‹{range}› ‹{symbol}›"), t!("vim-guide-ys")),
                    (format!("yss ‹{symbol}›"), t!("vim-guide-yss")),
                    (format!("ds ‹{symbol}›"), t!("vim-guide-ds")),
                    (
                        format!("cs ‹{}› ‹{}›", t!("vim-guide-old"), t!("vim-guide-new")),
                        t!("vim-guide-cs"),
                    ),
                ] {
                    push(Group::Edit, keys, title.into(), Modes::N);
                }
                continue;
            }
            let (group, description) = describe(entry);
            let label = if entry.arg == Arg::Char {
                let arg = match entry.kind {
                    Kind::Register
                    | Kind::Action(Action::Record | Action::Play | Action::InsertRegister) => {
                        t!("vim-guide-reg")
                    }
                    Kind::Action(Action::SetMark)
                    | Kind::Motion(Motion::Mark | Motion::MarkLine) => t!("vim-guide-mark"),
                    Kind::Surround => t!("vim-guide-delimiter"),
                    _ => t!("vim-guide-character"),
                };
                format!("{keys} ‹{arg}›")
            } else {
                keys.clone()
            };
            push(group, label, description, entry.modes);
            if let Kind::Operator(op) = entry.kind
                && entry.modes.contains(Mode::Normal)
            {
                let (_, verb) = labels::operator(op);
                let mut sequence = notation::parse(entry.keys);
                if let Some(&last) = sequence.last() {
                    let multiple = sequence.len() > 1;
                    sequence.push(last);
                    let mut doubled = key_label(&notation::write(&sequence));
                    if multiple {
                        doubled.push_str(&format!(" / {keys}{keys}"));
                    }
                    push(group, doubled, t!("vim-guide-line", verb = verb), Modes::N);
                }
            }
        }
        push(
            Group::Move,
            "1–9, 10, …".into(),
            t!("vim-guide-count").into(),
            Modes::NVO,
        );
        push(
            Group::History,
            "q".into(),
            t!("vim-guide-stop").into(),
            Modes::NV,
        );
        push(
            Group::Input,
            "Esc / Ctrl+c".into(),
            t!("vim-guide-cancel").into(),
            Modes::NVO,
        );
        // 与 Esc、Tab、Enter 等价的 Ctrl 按键在解析之前已经归一化。
        for (keys, group, title, modes) in [
            (
                "Ctrl+[",
                Group::Input,
                t!("vim-guide-action-escape"),
                Modes::V.with(Modes::I),
            ),
            (
                "Ctrl+i",
                Group::Search,
                t!("vim-guide-action-jump-forward"),
                Modes::N,
            ),
            (
                "Ctrl+m",
                Group::Move,
                t!("vim-guide-motion-line-down"),
                Modes::NVO,
            ),
            ("@@", Group::History, t!("vim-guide-last-macro"), Modes::NV),
            (
                "@:",
                Group::History,
                t!("vim-guide-last-command"),
                Modes::NV,
            ),
        ] {
            push(group, keys.into(), title.into(), modes);
        }
        for (keys, title) in list_shortcuts() {
            push(Group::Lists, keys.into(), title.into(), Modes::N);
        }
        for (key, title) in tree_shortcuts() {
            push(Group::Tree, key.to_string(), title.into(), Modes::N);
        }
        for mapping in app
            .vim_mappings()
            .into_iter()
            .filter(|m| !m.keys.is_empty())
        {
            let keys = key_label(&notation::write(&mapping.keys));
            let description = match mapping.to {
                Mapped::Keys(seq) => key_label(&notation::write(&seq)),
                Mapped::Command(name) => {
                    super::command::named_action(&name).map_or(name, |a| a.title().into())
                }
            };
            push(Group::Custom, keys, description, Modes::of(mapping.mode));
        }
        // 命令行拥有自己的输入条与历史记录，在这里单独标注模式。
        let register = t!("vim-guide-reg");
        for (keys, description) in [
            ("Enter".into(), t!("vim-guide-prompt-submit")),
            ("Esc".into(), t!("vim-guide-prompt-cancel")),
            ("↑ / ↓".into(), t!("vim-guide-prompt-history")),
            ("Tab / Shift+Tab".into(), t!("vim-guide-prompt-complete")),
            (
                format!("Ctrl+r ‹{register}›"),
                t!("vim-guide-prompt-register"),
            ),
            ("Ctrl+r Ctrl+w".into(), t!("vim-guide-prompt-word")),
        ] {
            sections[Group::Prompt as usize].entries.push(Shortcut {
                keys,
                description: description.into(),
                modes: t!("vim-guide-group-prompt").into(),
            });
        }
        sections.retain(|section| !section.entries.is_empty());
        Self {
            sections,
            group: None,
            selected: 0,
            scroll: 0.0,
            index_scroll: 0.0,
        }
    }

    pub fn len(&self) -> usize {
        self.group
            .map_or(self.sections.len(), |g| self.sections[g].entries.len())
    }

    pub fn offset(&self, row: f32, height: f32) -> f32 {
        self.scroll
            .clamp(0.0, (self.len() as f32 * row - height).max(0.0))
    }

    pub(in crate::app) fn scroll_by(&mut self, dy: f32, row: f32, height: f32) {
        self.scroll =
            (self.offset(row, height) + dy).clamp(0.0, (self.len() as f32 * row - height).max(0.0));
    }

    pub(in crate::app) fn open_group(&mut self, index: usize) {
        if index < self.sections.len() {
            self.index_scroll = self.scroll;
            self.selected = index;
            self.group = Some(index);
            self.scroll = 0.0;
        }
    }

    pub(in crate::app) fn back(&mut self) {
        self.group = None;
        self.scroll = self.index_scroll;
    }

    pub(in crate::app) fn key(&mut self, key: NamedKey, row: f32, height: f32) -> bool {
        let in_index = self.group.is_none();
        let jump = match key {
            NamedKey::Enter | NamedKey::ArrowRight if in_index => {
                self.open_group(self.selected);
                return true;
            }
            NamedKey::ArrowLeft | NamedKey::Backspace | NamedKey::Escape if !in_index => {
                self.back();
                return true;
            }
            NamedKey::ArrowDown => 1,
            NamedKey::ArrowUp => -1,
            NamedKey::PageDown => (height / row).max(1.0) as isize,
            NamedKey::PageUp => -((height / row).max(1.0) as isize),
            NamedKey::Home => -(self.len() as isize),
            NamedKey::End => self.len() as isize,
            _ => return false,
        };
        if in_index {
            self.selected = self
                .selected
                .saturating_add_signed(jump)
                .min(self.len() - 1);
            let top = self.selected as f32 * row;
            self.scroll = self.scroll.clamp((top + row - height).max(0.0), top);
        } else {
            self.scroll_by(jump as f32 * row, row, height);
        }
        true
    }
}

fn mode_label(modes: Modes) -> String {
    [
        (Mode::Normal, t!("vim-guide-ordinary")),
        (Mode::Visual, t!("vim-guide-visual")),
        (Mode::OperatorPending, t!("vim-guide-operator")),
        (Mode::Insert, t!("vim-guide-insert")),
    ]
    .into_iter()
    .filter_map(|(mode, label)| modes.contains(mode).then_some(label))
    .collect::<Vec<_>>()
    .join(" · ")
}

/// 尖括号仅属于 Vim 配置语法。卡片把组合键和功能键写成实际按键名。
fn key_label(keys: &str) -> String {
    let mut label = String::new();
    for key in notation::parse(keys) {
        let token = notation::write(&[key]);
        if let Some(named) = token.strip_prefix('<').and_then(|s| s.strip_suffix('>')) {
            if named == "lt" {
                label.push('<');
                continue;
            }
            if !label.is_empty() && !label.ends_with(' ') {
                label.push(' ');
            }
            match named {
                "CR" => label.push_str("Enter"),
                "BS" => label.push_str("Backspace"),
                _ => label.push_str(
                    &named
                        .replace("C-", "Ctrl+")
                        .replace("S-", "Shift+")
                        .replace("M-", "Alt+")
                        .replace("D-", "Cmd+"),
                ),
            }
            label.push(' ');
        } else {
            label.push_str(&token);
        }
    }
    label.trim_end().into()
}

fn describe(entry: &Entry) -> (Group, String) {
    let (group, text) = match entry.kind {
        Kind::Motion(v) => labels::motion(v),
        Kind::Action(v) => labels::action(v),
        Kind::TextObject(v) => {
            let (group, object) = labels::shape(v.shape);
            if matches!(
                v.shape,
                crow_vim::command::Shape::NextMatch | crow_vim::command::Shape::PreviousMatch
            ) {
                return (group, object.into());
            }
            return (
                group,
                if v.around {
                    t!("vim-guide-around", object = object)
                } else {
                    t!("vim-guide-inner", object = object)
                },
            );
        }
        Kind::Operator(op)
        | Kind::LineOperator(op)
        | Kind::WideOperator(op, _)
        | Kind::Synonym(op, _) => {
            let (group, verb) = labels::operator(op);
            let label = match entry.kind {
                Kind::Operator(_) if entry.modes.contains(Mode::Normal) => {
                    t!("vim-guide-with-motion", verb = verb)
                }
                Kind::WideOperator(_, true) => t!("vim-guide-wide-end", verb = verb),
                Kind::WideOperator(_, false) => t!("vim-guide-wide", verb = verb),
                Kind::Synonym(_, Shorthand::Motion(Motion::Right)) => {
                    t!("vim-guide-right", verb = verb)
                }
                Kind::Synonym(_, Shorthand::Motion(Motion::Left)) => {
                    t!("vim-guide-left", verb = verb)
                }
                Kind::Synonym(_, Shorthand::Motion(Motion::LineEnd)) => {
                    t!("vim-guide-end", verb = verb)
                }
                Kind::Synonym(_, Shorthand::Lines) | Kind::LineOperator(_) => {
                    t!("vim-guide-line", verb = verb)
                }
                _ => verb.to_owned(),
            };
            return (group, label);
        }
        Kind::Register => (Group::Copy, t!("vim-guide-register")),
        Kind::Force(Force::Charwise) => (Group::Select, t!("vim-guide-force-char")),
        Kind::Force(Force::Linewise) => (Group::Select, t!("vim-guide-force-line")),
        Kind::Force(Force::Blockwise) => (Group::Select, t!("vim-guide-force-block")),
        Kind::SmallDelete => (Group::Edit, t!("vim-guide-delete-selection")),
        Kind::Surround => (Group::Edit, t!("vim-guide-surround")),
    };
    (group, text.into())
}
