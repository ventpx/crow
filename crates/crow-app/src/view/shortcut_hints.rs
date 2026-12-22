//! 左下角的焦点推荐和居中的分类速查表。

use super::*;
use crate::app::Guide;
use crate::keymap::Os;

pub(super) fn draw(app: &mut App, frame: &mut Frame<'_>) {
    let Some(layout) = app.shortcut_hint_layout() else {
        return;
    };
    let p = &app.palette;
    let guide = app.shortcut_guide();
    let card = layout.card;
    frame.shadow(card, RADIUS_POPUP, 16.0, 4.0, p.shadow, None);
    if guide.is_none() {
        frame.blur_backdrop(card, RADIUS_POPUP, 6.0);
        frame.rounded(card, RADIUS_POPUP, p.popup_bg.alpha(0.78));
    } else {
        frame.rounded(card, RADIUS_POPUP, p.popup_bg);
    }
    let edge = Stroke::rounded_rect(card.inset(-0.5, -0.5), RADIUS_POPUP + 0.5);
    frame.stroke(&edge, 1.0, p.popup_border, frame.bounds());

    let header = layout.header;
    let body = layout.body;
    let footer = layout.footer;
    let row_h = layout.row_h;
    let context = app.shortcut_context_title();
    let title = match guide {
        Some(Guide::Vim) => Guide::Vim.title().to_owned(),
        Some(Guide::Current) => format!("{context}  ·  {}", Guide::Current.title()),
        None => format!("{context}  ·  {}", t!("workspace-shortcut-hints")),
    };
    let (x, y) = app.mouse_position();
    let mut detail = String::new();
    if guide.is_some() {
        for (section, &block) in app.shortcut_sections().iter().zip(&layout.sections) {
            if block.bottom() <= body.y || block.y >= body.bottom() {
                continue;
            }
            frame.rect_clipped(block, RADIUS_POPUP, p.text.alpha(0.045), body);
            // 标题随长分组停在可见区域顶端，滚动时不遮住下一个分组。
            let top = if body.h >= 2.0 * row_h {
                block.y.max(body.y).min(block.bottom() - row_h)
            } else {
                block.y
            };
            let bar = Rect::new(block.x + 10.0, top, block.w - 20.0, row_h);
            let clip = bar.intersect(body);
            ui_text(frame, app, bar.x, bar, section.title, p.accent, clip);
            let count = section.entries.len().to_string();
            let width = frame.measure(Font::ui(app.fonts.ui_small), &count);
            ui_text_small(
                frame,
                app,
                bar.right() - width,
                bar,
                &count,
                p.text_muted,
                clip,
            );
            let start = block.y + row_h;
            let list = Rect::new(
                block.x,
                bar.bottom(),
                block.w,
                (block.bottom() - bar.bottom()).max(0.0),
            )
            .intersect(body);
            let first = ((list.y - start) / row_h).floor() as usize;
            for (index, entry) in section.entries.iter().enumerate().skip(first) {
                let row = Rect::new(
                    block.x + 4.0,
                    start + index as f32 * row_h,
                    block.w - 8.0,
                    row_h,
                );
                if row.y >= list.bottom() {
                    break;
                }
                let desc = short_title(&entry.description, section.title);
                if draw_entry(app, frame, row, list, &entry.keys, desc) {
                    detail = if entry.modes.is_empty() {
                        entry.description.clone()
                    } else {
                        format!("{}   ·   {}", entry.description, entry.modes)
                    };
                }
            }
        }
        if layout.sections.is_empty() {
            ui_text(
                frame,
                app,
                body.x,
                body,
                t!("workspace-shortcut-empty"),
                p.text_muted,
                body,
            );
        }
    } else {
        frame.rect(
            Rect::new(header.x, header.bottom() - 1.0, header.w, 1.0),
            p.separator,
        );
        for (i, binding) in app.shortcut_hint_rows().iter().enumerate() {
            let row = Rect::new(
                body.x,
                body.y + i as f32 * row_h - layout.scroll,
                body.w,
                row_h,
            );
            if draw_entry(
                app,
                frame,
                row,
                body,
                &binding.label(Os::CURRENT),
                short_title(binding.action.title(), context),
            ) {
                detail = binding.action.title().to_owned();
            }
        }
    }
    if layout.max_scroll > 0.0 {
        let thumb = (body.h * body.h / (body.h + layout.max_scroll))
            .max(12.0)
            .min(body.h);
        let top = body.y + (body.h - thumb) * layout.scroll / layout.max_scroll;
        frame.rounded(
            Rect::new(body.right() + 3.0, top, 3.0, thumb),
            1.5,
            p.scrollbar,
        );
    }
    frame.rect(Rect::new(footer.x, footer.y, footer.w, 1.0), p.separator);
    let room = layout.button(Guide::Current).x - footer.x - 8.0;
    if guide.is_some() && room >= 120.0 {
        if detail.is_empty() {
            detail = format!("Esc  {}", t!("workspace-shortcut-back"));
        }
        let hint = ellipsize(frame, &detail, app.fonts.ui_small, room);
        ui_text_small(frame, app, footer.x, footer, &hint, p.text_muted, footer);
    }
    let mut links = Vec::new();
    if !detail.is_empty() && (room < 120.0 || guide.is_none()) {
        let hint = ellipsize(frame, &detail, app.fonts.ui_small, header.w);
        ui_text_small(frame, app, header.x, header, &hint, p.text, header);
    } else {
        let end = ui_text(frame, app, header.x, header, &title, p.text, header);
        if guide.is_some() && layout.max_scroll > 0.0 {
            let mut left = header.right();
            for section in app.shortcut_sections().iter().rev() {
                let w = frame.measure(Font::ui(app.fonts.ui_small), section.title) + 16.0;
                left -= w;
                if left < end + 16.0 {
                    links.clear();
                    break;
                }
                links.push(Rect::new(left, header.y, w, header.h));
            }
            links.reverse();
            for (section, &rect) in app.shortcut_sections().iter().zip(&links) {
                let color = if rect.contains(x, y) {
                    frame.rounded(rect.inset(1.0, 4.0), RADIUS_ROW, p.accent.alpha(0.12));
                    p.accent
                } else {
                    p.text_muted
                };
                ui_text_small(frame, app, rect.x + 8.0, rect, section.title, color, rect);
            }
        }
    }
    for target in Guide::ALL {
        let rect = layout.button(target);
        if guide == Some(target) || rect.contains(x, y) {
            frame.rounded(rect.inset(2.0, 3.0), RADIUS_ROW, p.accent.alpha(0.12));
        }
        let key = match target {
            Guide::Current => "F1",
            Guide::Vim => "V",
        };
        let left = draw_keys(app, frame, rect.inset(8.0, 0.0), key, rect);
        let title = ellipsize(
            frame,
            target.title(),
            app.fonts.ui_small,
            (rect.right() - left - 4.0).max(0.0),
        );
        ui_text_small(frame, app, left, rect, &title, p.accent, rect);
    }
    app.shortcut_hint_drawn(links);
}

fn short_title<'a>(title: &'a str, group: &str) -> &'a str {
    title
        .strip_prefix(group)
        .and_then(|s| s.strip_prefix('：').or_else(|| s.strip_prefix(": ")))
        .unwrap_or(title)
}

fn draw_entry(
    app: &App,
    frame: &mut Frame<'_>,
    row: Rect,
    body: Rect,
    keys: &str,
    title: &str,
) -> bool {
    let clip = row.intersect(body);
    if clip.h <= 0.0 {
        return false;
    }
    let p = &app.palette;
    let (x, y) = app.mouse_position();
    let hovered = clip.contains(x, y);
    if hovered {
        frame.rect_clipped(row.inset(0.0, 0.5), RADIUS_ROW, p.accent.alpha(0.12), clip);
    }
    let inner = row.inset(6.0, 0.0);
    let left = draw_keys(app, frame, inner, keys, clip);
    let text = ellipsize(frame, title, app.fonts.ui, (inner.right() - left).max(0.0));
    ui_text(frame, app, left, row, &text, p.text, clip);
    hovered && (app.shortcut_guide().is_some() || text.as_ref() != title)
}

/// 先放完整键帽，再把余下的宽度给说明。超长的自定义按键按可用宽度缩放。
fn draw_keys(app: &App, frame: &mut Frame<'_>, row: Rect, keys: &str, clip: Rect) -> f32 {
    let p = &app.palette;
    let mut size = app.fonts.ui_small;
    let measured = frame.measure(Font::mono(size), keys);
    let available = (row.w - 12.0).max(1.0);
    if measured > available {
        size *= available / measured;
    }
    let w = (measured + 12.0).max(24.0).min(row.w);
    let h = (app.fonts.ui_small + 7.0).min(row.h - 3.0);
    let cap = Rect::new(row.x, (row.y + (row.h - h) / 2.0).round(), w, h);
    frame.rect_clipped(cap, RADIUS_ROW, p.accent.alpha(0.16), clip);
    let x = cap.x + (w - measured.min(available)) / 2.0;
    mono_label(frame, app, size, (x, cap), keys, p.text, clip);
    cap.right() + 8.0
}
