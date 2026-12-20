//! 左下角的快捷键推荐与 Vim 速查，绘制和输入共用卡片布局。

use super::*;
use crate::icons::Direction;
use crate::keymap::Os;

pub(super) fn draw(app: &mut App, frame: &mut Frame<'_>) {
    let Some(layout) = app.shortcut_hint_layout() else {
        return;
    };
    let card = layout.card;
    let p = &app.palette;
    frame.shadow(card, RADIUS_POPUP, 16.0, 4.0, p.shadow, None);
    frame.blur_backdrop(card, RADIUS_POPUP, 6.0);
    frame.rounded(card, RADIUS_POPUP, p.popup_bg.alpha(0.78));
    let edge = Stroke::rounded_rect(card.inset(-0.5, -0.5), RADIUS_POPUP + 0.5);
    frame.stroke(&edge, 1.0, p.popup_border, frame.bounds());

    let vim = app.vim_reference();
    let section = vim.and_then(|v| v.group.map(|g| &v.sections[g]));
    let header = layout.header;
    let title = match (vim, section) {
        (_, Some(section)) => format!("{}  ›  {}", t!("vim-guide-title"), section.title),
        (Some(_), _) => t!("vim-guide-title").into(),
        _ => t!("workspace-shortcut-hints").into(),
    };
    ui_text_small(frame, app, header.x, header, &title, p.text_muted, header);
    frame.rect(
        Rect::new(header.x, header.bottom() - 1.0, header.w, 1.0),
        p.separator,
    );

    let (x, y) = app.mouse_position();
    let body = layout.body;
    let row_h = layout.row_h;
    if let Some(v) = vim {
        let offset = v.offset(row_h, body.h);
        let first = (offset / row_h).floor() as usize;
        let end = ((offset + body.h) / row_h).ceil() as usize;
        for index in first..end.min(v.len()) {
            let row = layout.row(index, offset);
            let clip = row.intersect(body);
            if let Some(section) = section {
                let entry = &section.entries[index];
                let key_w = frame.measure(Font::ui(app.fonts.ui_small), &entry.keys) + 14.0;
                let text_w = (row.w - key_w - popover::PAD_X).max(0.0);
                let title = ellipsize(frame, &entry.description, app.fonts.ui, text_w);
                let main = Rect::new(row.x, row.y + 1.0, text_w, row.h * 0.54);
                let sub = Rect::new(
                    row.x,
                    main.bottom(),
                    text_w,
                    row.bottom() - main.bottom() - 1.0,
                );
                ui_text(frame, app, main.x, main, &title, p.text, clip);
                ui_text_small(
                    frame,
                    app,
                    sub.x,
                    sub,
                    &entry.modes,
                    p.text_muted,
                    sub.intersect(clip),
                );
                draw_keycap(app, frame, row, &entry.keys, clip);
            } else {
                let section = &v.sections[index];
                if row.contains(x, y) || index == v.selected {
                    frame.rect_clipped(row.inset(0.0, 1.0), RADIUS_ROW, p.selected_inactive, body);
                }
                ui_text(
                    frame,
                    app,
                    row.x + TEXT_PAD,
                    row,
                    section.title,
                    p.text,
                    clip,
                );
                icons::chevron(
                    frame,
                    (row.right() - TEXT_PAD, row.y + row.h / 2.0),
                    6.0,
                    Direction::Right,
                    p.text_muted,
                    clip,
                );
            }
        }
        let content = v.len() as f32 * row_h;
        if content > body.h && body.h > 0.0 {
            let thumb = (body.h * body.h / content).max(12.0).min(body.h);
            let top = body.y + (body.h - thumb) * offset / (content - body.h);
            frame.rounded(
                Rect::new(body.right() + 3.0, top, 3.0, thumb),
                1.5,
                p.scrollbar,
            );
        }
    } else {
        for (index, binding) in app
            .shortcut_hint_rows()
            .iter()
            .take((body.h / row_h) as usize)
            .enumerate()
        {
            let row = layout.row(index, 0.0);
            let key = binding.label(Os::CURRENT);
            let key_w = frame.measure(Font::ui(app.fonts.ui_small), &key) + 14.0;
            let title = ellipsize(
                frame,
                binding.action.title(),
                app.fonts.ui,
                (row.w - key_w - popover::PAD_X).max(0.0),
            );
            ui_text(frame, app, row.x, row, &title, p.text, row);
            draw_keycap(app, frame, row, &key, row);
        }
    }
    let footer = layout.footer;
    let (hint, clickable) = match (vim, section) {
        (_, Some(_)) => (t!("vim-guide-back"), true),
        (Some(_), _) => (t!("vim-guide-choose"), false),
        _ => (t!("vim-guide-open"), true),
    };
    frame.rect(Rect::new(footer.x, footer.y, footer.w, 1.0), p.separator);
    if clickable && footer.contains(x, y) {
        frame.rounded(footer.inset(0.0, 1.0), RADIUS_ROW, p.selected_inactive);
    }
    ui_text_small(
        frame,
        app,
        footer.x + TEXT_PAD,
        footer,
        hint,
        if clickable { p.accent } else { p.text_muted },
        footer,
    );
    if vim.is_none() {
        icons::chevron(
            frame,
            (footer.right() - TEXT_PAD, footer.y + footer.h / 2.0),
            6.0,
            Direction::Right,
            p.text_muted,
            footer,
        );
    }
    app.shortcut_hint_drawn();
}
