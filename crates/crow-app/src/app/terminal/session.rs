//! 终端现场：保存工作目录、标签位置、面板状态和最近输出的文件名，恢复时重新启动 shell。

use super::split_layout::PaneLayout;
use super::*;
use crow_config::{Json, Session, TerminalEditor};
use crow_editor::DocumentId;

/// 现场里的一个 shell：工作目录、名字、从菜单选的 shell 和保存最近输出的文件名（空的是没有）。
#[derive(Clone)]
struct SavedShell {
    cwd: PathBuf,
    name: String,
    shell: Option<String>,
    output: String,
    pane: Json,
}

impl App {
    /// `slots` 只包括会保存的文件和备份；终端位置不计算临时输出和无备份的新文件。
    pub(in crate::app) fn terminal_session_with_tabs(
        &self,
        slots: &[(DocumentId, usize)],
    ) -> Option<TerminalSession> {
        let t = &self.terminal;
        // 保留扁平的 shell 顺序，旧版本仍能读取每个目录和输出。
        let mut columns: Vec<Vec<SavedShell>> = vec![Vec::new(); t.group_count()];
        let mut active = None;
        let focused = t.tab().map(|tab| tab.id);
        for (at, column) in columns.iter_mut().enumerate() {
            for root in t.group_tabs(at) {
                for (tab, pane) in saved_panes(root) {
                    if Some(tab.id) == focused {
                        active = Some((at, column.len()));
                    }
                    column.push(SavedShell {
                        cwd: bytes_path(&tab.cwd),
                        name: tab.name.clone(),
                        shell: tab.shell.clone(),
                        output: tab.output.clone().unwrap_or_default(),
                        pane,
                    });
                }
            }
        }
        for (i, cwd) in t.want.iter().enumerate() {
            let at = t.want_groups.get(i).copied().unwrap_or(t.group_at);
            if let Some(column) = columns.get_mut(at) {
                column.push(SavedShell {
                    cwd: bytes_path(cwd),
                    pane: t.want_panes.get(i).cloned().unwrap_or(Json::Null),
                    name: t.want_names.get(i).cloned().unwrap_or_default(),
                    shell: t.want_shells.get(i).cloned().flatten(),
                    output: t.want_outputs.get(i).cloned().unwrap_or_default(),
                });
            }
        }
        // 只有临时命令的那一栏不记。
        let mut placements = Vec::new();
        for (pane, id) in self.editor.panes.tree.panes().into_iter().enumerate() {
            let (tabs, current) = self.editor.pane_tabs(id);
            let mut tab = 0;
            for doc in tabs {
                let terminal = columns
                    .iter()
                    .enumerate()
                    .any(|(at, column)| !column.is_empty() && t.editor_at(at) == Some(doc));
                if terminal {
                    placements.push((
                        doc,
                        TerminalEditor {
                            pane,
                            tab,
                            active: current == Some(doc),
                        },
                    ));
                }
                if terminal || slots.iter().any(|(id, _)| *id == doc) {
                    tab += 1;
                }
            }
        }
        let active = active.map_or(0, |(at, index)| {
            columns[..at].iter().map(Vec::len).sum::<usize>() + index
        });
        let groups: Vec<TerminalGroup> = columns
            .iter()
            .enumerate()
            .filter(|(_, column)| !column.is_empty())
            .map(|(at, column)| TerminalGroup {
                tabs: column.len(),
                share: t.groups.get(at).map_or(1.0, |group| group.share),
                other_dock: t.editor_at(at).is_none() && t.group_dock(at) == Dock::Other,
                editor: t.editor_at(at).and_then(|id| {
                    placements
                        .iter()
                        .find(|(doc, _)| *doc == id)
                        .map(|(_, place)| *place)
                }),
            })
            .collect();
        let all: Vec<_> = columns.into_iter().flatten().collect();
        let saving = self.terminal_outputs_dir().is_some();
        (!all.is_empty()).then(|| TerminalSession {
            active: t.want_active.unwrap_or(active),
            tabs: all.iter().map(|s| s.cwd.clone()).collect(),
            names: all.iter().map(|s| s.name.clone()).collect(),
            shells: (all.iter())
                .map(|s| s.shell.clone().unwrap_or_default())
                .collect(),
            outputs: (all.iter())
                .filter(|_| saving)
                .map(|s| s.output.clone())
                .collect(),
            panes: if all.iter().any(|s| s.pane != Json::Null) {
                all.iter().map(|s| s.pane.clone()).collect()
            } else {
                Vec::new()
            },
            open: t.primary.open,
            other_open: t.other.open && groups.iter().any(|g| g.other_dock),
            maximized: t.primary.maximized,
            other_maximized: t.other.maximized && groups.iter().any(|g| g.other_dock),
            right: groups
                .iter()
                .any(|g| g.other_dock)
                .then(|| self.terminal_right()),
            groups: if groups.len() > 1 || groups.iter().any(|g| g.editor.is_some() || g.other_dock)
            {
                groups
            } else {
                Vec::new()
            },
        })
    }

    /// 打开目录时按现场重开上次的终端标签，各在原来的目录里，先写回上次的输出（程序不恢复）。
    ///
    /// 已有 shell 时不动；面板保存时等打开面板再建，编辑器中的 shell 立即恢复。
    pub(in crate::app) fn restore_terminal(&mut self, session: &TerminalSession) {
        let root = self.editor.root().map(PathBuf::from);
        let enabled = self.config.terminal_enabled.unwrap_or(false);
        if !enabled
            || self.config.terminal_restore_session == Some(false)
            || self.terminal.tab_count() > 0
            || !self.terminal.want.is_empty()
        {
            return;
        }
        let mut markers: Vec<_> = self.terminal.groups.iter().map(|g| g.editor).collect();
        let missing = session.groups.iter().enumerate().any(|(at, group)| {
            group.editor.is_some()
                && markers
                    .get(at)
                    .copied()
                    .flatten()
                    .and_then(|id| self.editor.document(id))
                    .is_none()
        });
        if missing {
            // 通常备份恢复已放好标签；直接恢复终端时也用同一套插槽合并，避免重复创建。
            let captured: Vec<_> = self
                .editor
                .documents
                .iter()
                .filter_map(|doc| self.session_tab(doc).map(|tab| (doc.id, tab)))
                .collect();
            let mut saved = self.current_session().cloned().unwrap_or_else(|| {
                let slots: Vec<_> = captured
                    .iter()
                    .enumerate()
                    .map(|(at, (id, _))| (*id, at))
                    .collect();
                Session {
                    tabs: captured.iter().map(|(_, tab)| tab.clone()).collect(),
                    active: self.editor.active().and_then(|doc| {
                        slots
                            .iter()
                            .find(|(id, _)| *id == doc.id)
                            .map(|(_, at)| *at)
                    }),
                    panes: self.session_panes(&slots),
                    ..Session::default()
                }
            });
            saved.terminal = Some(session.clone());
            let opened: Vec<_> = saved
                .tabs
                .iter()
                .map(|tab| {
                    captured
                        .iter()
                        .find(|(_, found)| found == tab)
                        .map(|(id, _)| *id)
                })
                .collect();
            markers = crate::app::lifecycle::backup::restore_session_panes(
                &mut self.editor,
                &saved,
                &opened,
                &markers,
            );
        }
        let t = &mut self.terminal;
        // 目录按打开的目录所在的主机换算：现场中远端终端的目录可以只有那台主机上的路径，
        // 不换算会在本机启动 shell。
        let dirs: Vec<PathBuf> = (session.tabs.iter())
            .map(|dir| match &root {
                Some(root) => helper::terminal_path(root, dir.clone()),
                None => dir.clone(),
            })
            .collect();
        t.want = dirs.iter().map(|p| os_bytes(p.as_os_str())).collect();
        t.want_names.clone_from(&session.names);
        t.want_panes = session.panes.iter().take(dirs.len()).cloned().collect();
        t.want_outputs.clone_from(&session.outputs);
        // 远端目录的 shell 是那台主机上的路径，无法在本机检查；建标签时按那台主机上检测到的
        // shell 确认。
        let saved = session.shells.iter().zip(&dirs);
        t.want_shells = saved
            .map(|(command, dir)| {
                let usable =
                    |c: &String| crow_backend::locate(dir).is_some() || shells::still_usable(c);
                Some(command.clone()).filter(|c| !c.is_empty() && usable(c))
            })
            .collect();
        t.want_active = Some(session.active);
        // 分栏：先放好各栏，标签建出来时放进各自那一栏。
        t.groups.clear();
        t.group_at = 0;
        t.panel_at = 0;
        t.want_groups.clear();
        if session.groups.len() > 1
            || session
                .groups
                .iter()
                .any(|g| g.editor.is_some() || g.other_dock)
        {
            for (at, group) in session.groups.iter().enumerate() {
                // 正在用的一栏的标签在 `tabs` 里，这里仍记该栏原来的份额和编辑器标签。
                let mut restored = groups::TermGroup::empty(group.share);
                restored.editor = markers.get(at).copied().flatten();
                if restored.editor.is_none() && group.other_dock {
                    restored.dock = Dock::Other;
                }
                t.groups.push(restored);
                t.want_groups.extend(std::iter::repeat_n(at, group.tabs));
            }
            let panel = t.panel_groups().next().unwrap_or(0);
            t.panel_at = panel;
        }
        let other = session
            .groups
            .iter()
            .any(|group| group.other_dock && group.editor.is_none());
        t.primary.maximized = session.maximized;
        t.primary.grow = None;
        t.other = DockState {
            maximized: other && session.other_maximized,
            ..DockState::default()
        };
        if session.open && session.maximized && session.other_open {
            t.other.maximized = false;
        }
        let editor_sessions = t.groups.iter().any(|group| group.editor.is_some());
        let (mut open, mut other_open) = (session.open, other && session.other_open);
        // 保存之后默认位置换了边：对调两侧，各栏回到原来的一侧。
        if session
            .right
            .is_some_and(|right| right != self.terminal_right())
        {
            self.terminal.swap_docks();
            (open, other_open) = (other_open, open);
        }
        self.sync_terminal_editor_visibility();
        self.set_terminal_open(open);
        self.set_dock_open(Dock::Other, other_open);
        if open || other_open || editor_sessions {
            self.start_terminal();
        }
    }

    /// 窗口建好时按现场恢复终端：启动时恢复的目录在窗口创建之前打开，当时还不能启动辅助进程。
    ///
    /// 后台还在读取目录的标签时不在这里恢复：终端随标签一起恢复（见 `App::poll_prepared_tabs`），
    /// 否则编辑区里的终端标签会建两次。面板直接到位，没有打开动画；测量启动时间时不恢复。
    pub(in crate::app) fn restore_terminal_for_window(&mut self) {
        if self.frame.bench.silent() || self.restoring_tabs() {
            return;
        }
        let session = self.current_session();
        if let Some(terminal) = session
            .as_ref()
            .and_then(|session| session.terminal.clone())
        {
            let aux = session.and_then(|session| session.aux.clone());
            self.restore_terminal(&terminal);
            if aux.is_some() {
                self.restore_aux_session(aux.as_ref());
            }
            self.terminal.primary.motion = None;
            self.terminal.other.motion = None;
        }
    }
}

// 只保存白名单命令和明确给出的会话编号，绝不回放原命令行或提示词。
fn resume_command(command: &str) -> Option<String> {
    let mut words = command.split_whitespace();
    let program = words
        .next()?
        .rsplit(['/', '\\'])
        .next()?
        .to_ascii_lowercase();
    let name = program
        .strip_suffix(".exe")
        .or_else(|| program.strip_suffix(".cmd"))
        .unwrap_or(&program);
    let args: Vec<_> = words.collect();
    let (fallback, prefix, id) = match name {
        "codex" => {
            if matches!(
                args.first(),
                Some(&("exec" | "e" | "review" | "app-server" | "mcp-server"))
            ) {
                return None;
            }
            (
                "codex resume",
                "codex resume",
                args.windows(2).find(|p| p[0] == "resume").map(|p| p[1]),
            )
        }
        "claude" | "agy" => {
            if args
                .iter()
                .any(|w| matches!(*w, "-p" | "--print" | "--hub"))
            {
                return None;
            }
            let (fallback, prefix, flag) = if name == "claude" {
                ("claude --resume", "claude --resume", "--resume")
            } else {
                ("agy --continue", "agy --conversation", "--conversation")
            };
            let id = args
                .windows(2)
                .find(|p| {
                    p[0] == flag || p[0] == "-r" || name == "claude" && p[0] == "--session-id"
                })
                .map(|p| p[1]);
            (fallback, prefix, id)
        }
        _ => return None,
    };
    let id = id.map(|s| s.trim_matches(['"', '\''])).filter(|s| {
        s.len() == 36
            && s.bytes().enumerate().all(|(i, b)| {
                if matches!(i, 8 | 13 | 18 | 23) {
                    b == b'-'
                } else {
                    b.is_ascii_hexdigit()
                }
            })
    });
    Some(id.map_or_else(|| fallback.to_owned(), |id| format!("{prefix} {id}")))
}

pub(super) fn resume_input(pane: &Json) -> Option<Vec<u8>> {
    let saved = pane.as_object()?.get("resume")?.as_str()?;
    // 状态文件也可能被改写；只允许重新生成的规范形式，不附加回车。
    (resume_command(saved)? == saved).then(|| saved.as_bytes().to_vec())
}

fn layout_json(layout: &PaneLayout) -> Json {
    match layout {
        PaneLayout::Pane(_) => Json::Null,
        PaneLayout::Split { axis, children } => {
            let axis = match axis {
                None => "auto",
                Some(Axis::Row) => "row",
                Some(Axis::Column) => "column",
            };
            let children = children.iter().map(|(share, node)| {
                Json::Array(vec![Json::Number(*share as f64), layout_json(node)])
            });
            Json::object([
                ("axis", Json::String(axis.into())),
                ("children", Json::Array(children.collect())),
            ])
        }
    }
}

fn read_layout(value: &Json, ids: &mut impl Iterator<Item = u16>) -> Option<PaneLayout> {
    if *value == Json::Null {
        return Some(PaneLayout::Pane(ids.next()?));
    }
    let obj = value.as_object()?;
    let axis = match obj.get("axis")?.as_str()? {
        "auto" => None,
        "row" => Some(Axis::Row),
        "column" => Some(Axis::Column),
        _ => return None,
    };
    let children = obj.get("children")?.as_array()?;
    if children.len() < 2 {
        return None;
    }
    let children = children
        .iter()
        .map(|v| {
            let [weight, node] = v.as_array()? else {
                return None;
            };
            let share = weight.as_number()? as f32;
            if !share.is_finite() || share <= 0.0 {
                return None;
            }
            Some((share, read_layout(node, ids)?))
        })
        .collect::<Option<_>>()?;
    Some(PaneLayout::Split { axis, children })
}

pub(super) fn saved_panes(root: &TermTab) -> Vec<(&TermTab, Json)> {
    let mut panes = root.split_order();
    let mut layout = root.split.as_ref().map(|s| s.layout.clone());
    panes.retain(|tab| {
        if tab.run.is_some() {
            if let Some(tree) = &mut layout {
                tree.remove(tab.id);
            }
            return false;
        }
        true
    });
    let focus = panes.iter().position(|tab| tab.id == root.id).unwrap_or(0);
    let split = panes.len() > 1;
    panes
        .into_iter()
        .enumerate()
        .map(|(i, tab)| {
            let mut fields = Vec::new();
            if split && i == 0 {
                fields.push(("layout", layout_json(layout.as_ref().unwrap())));
                fields.push(("focus", Json::Number(focus as f64)));
            } else if split {
                fields.push(("child", Json::Bool(true)));
            }
            if tab.ended.is_none()
                && let Some(command) = tab.busy().and_then(resume_command)
            {
                fields.push(("resume", Json::String(command)));
            }
            (
                tab,
                if fields.is_empty() {
                    Json::Null
                } else {
                    Json::object(fields)
                },
            )
        })
        .collect()
}

pub(super) fn is_child(value: &Json) -> bool {
    value
        .as_object()
        .and_then(|v| v.get("child"))
        .and_then(Json::as_bool)
        == Some(true)
}

/// 所有 shell 都已分配新编号，再按叶子顺序组装。损坏的布局退回独立标签。
pub(super) fn join_panes(panes: &mut Vec<TermTab>, first: &Json) -> Option<TermTab> {
    let obj = first.as_object()?;
    let mut ids = panes.iter().map(|tab| tab.id);
    let layout = read_layout(obj.get("layout")?, &mut ids)?;
    if ids.next().is_some() || panes.len() < 2 {
        return None;
    }
    let at = (obj.get("focus")?.as_number()? as usize).min(panes.len() - 1);
    let mut root = panes.remove(at);
    root.split = Some(Box::new(TermSplit {
        others: std::mem::take(panes),
        at,
        layout,
    }));
    Some(root)
}

#[cfg(test)]
mod tests;
