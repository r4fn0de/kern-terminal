use rune::tok::TextStyle;
use rune::{Cx, El, col, icon, row, text};
use rune_kit::{Button, ControlSize, Toast, ToastRegion};

use crate::app::state::State;
use crate::config::theme::{app_style, elevate_card, terminal_colors_with_custom};
use crate::config::{SIDEBAR_MAX_W, SIDEBAR_MIN_W, TabLayout};
use crate::ui::chat::agent_chat::pane_body;
use crate::ui::chat::model_picker::model_picker;
use crate::ui::chrome::sidebar::{
    session_header, sidebar, sidebar_resize_handle, split_traffic_chrome,
};
use crate::ui::chrome::tab_bar::horizontal_tab_bar;
use crate::ui::overlays::agent_center::agent_center;
use crate::ui::overlays::history_search::history_search;
use crate::ui::overlays::palette::command_palette;
use crate::ui::overlays::plugin_modal::plugin_modal;
use crate::ui::overlays::plugin_panel::plugin_panel;
use crate::ui::overlays::session_picker::session_picker;

pub(crate) fn view(s: &State, cx: &mut Cx<State>) -> El {
    let system_dark = cx.system_dark();
    s.system_dark.set(Some(system_dark));
    let dark = s.effective_dark(system_dark);
    s.observed_dark.set(Some(dark));
    if s.applied_dark != Some(dark)
        && let Some(waker) = &s.waker
    {
        waker();
    }
    let theme = s.terminal_theme(dark);
    let (k, pal) = app_style(dark, theme.as_ref());
    let colors = terminal_colors_with_custom(&k, dark, theme.as_ref());

    let split = s
        .panes
        .iter()
        .filter(|pane| pane.group == s.active_group())
        .nth(1)
        .is_some();
    let pane_motion_instant = s.pane_motion_instant.get();
    let sidebar_motion_instant = s.sidebar_motion_instant.get();

    let (surface, header_dark) = crate::config::theme::pane_surface(s, s.pane(), colors, dark);
    let opacity = s.config.terminal_opacity();
    let effective_card_bg = surface.unwrap_or(colors.bg);
    let header_pal = pal.for_header(dark, header_dark);
    let inset = cx.titlebar_inset();
    let horizontal = s.tab_layout() == TabLayout::Horizontal;
    let content = if split {
        if !horizontal && !s.config.sidebar {
            let mut content = col()
                .key("split-terminal")
                .w_full()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .min_h(0.0)
                .child(split_traffic_chrome(&pal, inset))
                .child(crate::ui::chrome::panes::pane_strip(s, &k, colors, pal));
            if pane_motion_instant {
                content = content.transition(rune::Transition::none());
            }
            content
        } else {
            crate::ui::chrome::panes::pane_strip(s, &k, colors, pal)
        }
    } else {
        let terminal = col()
            .key("terminal-area")
            .w_full()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .min_h(0.0)
            .padding(if s.chat_for_pane(s.active).is_some() {
                0.0
            } else {
                8.0
            })
            .pb(0.0)
            .child(pane_body(s, s.active, &k, colors));
        let header_inset = (!horizontal && !s.config.sidebar).then_some(inset);
        let mut card = col()
            .key("card")
            .matched(format!("pane-surface-{}", s.pane().motion_id))
            .matched_crop()
            .motion(rune::tok::motion::SNAPPY)
            .w_full()
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .min_h(0.0)
            .radius(10.0)
            .clip_rounded(10.0)
            .fill(effective_card_bg.alpha(opacity))
            .border(
                1.0,
                if dark {
                    rune::Color::WHITE.alpha(0.12)
                } else {
                    rune::Color::BLACK.alpha(0.10)
                },
            );
        if pane_motion_instant {
            card = card.transition(rune::Transition::none());
        }
        if s.chat_for_pane(s.active).is_none() {
            card = card.child(session_header(s, &header_pal, header_dark, header_inset));
        }
        crate::ui::chrome::panes::single_pane_strip(
            s,
            elevate_card(card.child(terminal), &k, dark).h_full(),
        )
    };
    let content = if pane_motion_instant {
        content.instant_changes()
    } else {
        content
    };
    s.pane_motion_instant.set(false);
    s.sidebar_motion_instant.set(false);

    // The tinted window backdrop (a blurred material unless solid) is applied last by
    // `window_surface`; navigation and the terminal card sit above it.
    let footer = crate::ui::chrome::status_bar::status_bar(s, dark);
    // Tab navigation remounts the horizontal strip: landing icons and rows instantly
    // beats crossfading them on every switch, while genuine app changes still animate.
    // The sidebar keeps its own enter/exit motion even during navigation.
    let navigation = |strip: rune::El| {
        if pane_motion_instant {
            strip.instant_changes()
        } else {
            strip
        }
    };
    let root = if horizontal {
        let mut root = col()
            .key("root")
            .child(navigation(horizontal_tab_bar(
                s,
                &k,
                pal,
                inset,
                cx.window_size().0,
            )))
            .child(
                col()
                    .key("body")
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .min_h(0.0)
                    .pr(6.0)
                    .pb(6.0)
                    .pl(6.0)
                    .child(content),
            );
        if let Some(footer) = footer {
            root = root.child(footer);
        }
        root
    } else if s.config.sidebar {
        let sidebar_w = s.config.sidebar_width.clamp(SIDEBAR_MIN_W, SIDEBAR_MAX_W);
        let body = row()
            .key("main")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .min_h(0.0)
            .child({
                let sidebar = sidebar(s, &k, pal, inset);
                if sidebar_motion_instant {
                    sidebar.instant_changes()
                } else {
                    sidebar
                }
            })
            .child(
                col()
                    .key("body")
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .h_full()
                    .py(6.0)
                    .pr(6.0)
                    .child(content),
            )
            .child(sidebar_resize_handle(pal).absolute(sidebar_w - 3.0, 0.0));
        let mut root = col().key("root").child(body);
        if let Some(footer) = footer {
            root = root.child(footer);
        }
        root
    } else {
        let body = row()
            .key("main")
            .grow(1.0)
            .shrink()
            .min_w(0.0)
            .min_h(0.0)
            .child(
                col()
                    .key("body")
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .h_full()
                    .padding(6.0)
                    .child(content),
            );
        let mut root = col().key("root").child(body);
        if let Some(footer) = footer {
            root = root.child(footer);
        }
        root
    };
    let mut root = root
        .w_full()
        .h_full()
        .on_window_focus(|s: &mut State, focused, tx| {
            s.window_focused = focused;
            s.pane_mut().session.send_focus(focused);
            tx.live_only();
        });

    if let Some(search) = &s.search {
        let (index, count) = s.search_position();
        let pending = search.remaining > 0;
        let label = if search.query.is_empty() {
            String::from("Search…")
        } else if count == 0 {
            if pending {
                format!("{}   Searching…", search.query)
            } else {
                format!("{}   no results", search.query)
            }
        } else if pending {
            format!("{}   {}/{}…", search.query, index + 1, count)
        } else {
            format!("{}   {}/{}", search.query, index + 1, count)
        };
        let search_bar = row()
            .key("search")
            .absolute(
                s.panes[s.active].grid[0] + 12.0,
                s.panes[s.active].grid[1] + s.panes[s.active].grid[3] - 34.0,
            )
            .h(28.0)
            .px(10.0)
            .center_y()
            .radius(8.0)
            .fill(k.c.bg_base.alpha(0.96))
            .border(1.0, k.c.border_base)
            .child(
                text(label)
                    .font(TextStyle::new(12.0, 400.0))
                    .color(k.c.text_base),
            );
        root = root.child(k.elevate(search_bar, &k.elevation.floating));
    }
    if let Some(target) = &s.confirm_close {
        let (title, body) = match target {
            crate::app::state::CloseTarget::Pane(motion_id) => {
                let title = s
                    .panes
                    .iter()
                    .find(|pane| pane.motion_id == *motion_id)
                    .map(|pane| pane.title.clone())
                    .unwrap_or_default();
                (
                    format!("Close “{title}”?"),
                    "A command is still running in this tab.",
                )
            }
            crate::app::state::CloseTarget::Tab { group, panes } => {
                let title = if s.panes.iter().any(|pane| pane.group == *group) {
                    s.tab_display_title(*group)
                } else {
                    String::new()
                };
                let body = if panes.len() > 1 {
                    "A command is running. All panes in this tab will close."
                } else {
                    "A command is still running in this tab."
                };
                (format!("Close “{title}”?"), body)
            }
            crate::app::state::CloseTarget::Saved { name, group, .. } => {
                let label = s
                    .saved_sessions
                    .get(name)
                    .and_then(|tabs| group.and_then(|id| tabs.iter().find(|tab| tab.id == id)))
                    .map(|tab| tab.display_label().to_owned())
                    .unwrap_or_else(|| String::from("shell"));
                (
                    format!("Close “{label}” in “{name}”?"),
                    "Closing this tab will end its terminal sessions.",
                )
            }
        };
        let (width, height) = cx.window_size();
        let dialog = col()
            .key("confirm-close")
            .role("alertdialog")
            .label(title.clone())
            .modal(false, |s: &mut State| s.confirm_close = None)
            .absolute(
                ((width - 320.0) / 2.0).max(8.0),
                ((height - 150.0) / 2.0).max(8.0),
            )
            .w(320.0)
            .gap(10.0)
            .padding(16.0)
            .radius(10.0)
            .fill(k.c.bg_base)
            .border(1.0, k.c.border_base)
            .child(
                text(title)
                    .font(TextStyle::new(13.0, 600.0))
                    .color(k.c.text_base)
                    .truncate(),
            )
            .child(
                text(body)
                    .font(TextStyle::new(11.5, 400.0))
                    .color(k.c.text_muted),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(col().grow(1.0))
                    .child(
                        Button::new("Cancel")
                            .control_size(ControlSize::Small)
                            .press_on_return(true)
                            .on_press(|s: &mut State| s.confirm_close = None)
                            .build(&k)
                            .key("confirm-close-cancel"),
                    )
                    .child(
                        Button::new("Close")
                            .control_size(ControlSize::Small)
                            .press_on_return(true)
                            .on_press(|s: &mut State, tx: &mut rune::Tx| {
                                s.confirm_close_target(tx);
                            })
                            .build(&k)
                            .key("confirm-close-accept"),
                    ),
            );
        root = root.child(k.elevate(dialog, &k.elevation.floating));
    }
    if s.palette.is_some() {
        let (width, height) = cx.window_size();
        let palette = command_palette(s, &k, width, height);
        root = root.child(k.elevate(palette, &k.elevation.floating));
    }
    if s.history_search.is_some() {
        let (width, height) = cx.window_size();
        let search = history_search(s, &k, width, height);
        root = root.child(k.elevate(search, &k.elevation.floating));
    }
    if let Some(picker) = model_picker(s, &k, cx.window_size().0) {
        root = root.child(k.elevate(picker, &k.elevation.floating));
    }
    if s.agent_center.is_some() {
        let (width, height) = cx.window_size();
        let center = agent_center(s, &k, width, height);
        root = root.child(k.elevate(center, &k.elevation.floating));
    }
    if s.sessions.is_some() {
        let (width, height) = cx.window_size();
        let scrim = rune::el()
            .key("session-picker-scrim")
            .absolute(0.0, 0.0)
            .w(width)
            .h(height)
            .fill(rune::Color::BLACK.alpha(0.001))
            .on_press(|s: &mut State, _tx: &mut rune::Tx| s.sessions = None)
            .a11y_hidden();
        root = root.child(scrim);
        let picker = session_picker(s, &k, width, height);
        root = root.child(k.elevate(picker, &k.elevation.floating));
    }
    if let Some(chat) = s.pane().chat.as_ref().filter(|chat| chat.history_menu) {
        let (width, height) = cx.window_size();
        let scrim = rune::el()
            .key("chat-history-scrim")
            .absolute(0.0, 0.0)
            .w(width)
            .h(height)
            .fill(rune::Color::BLACK.alpha(0.001))
            .on_press(|s: &mut State, _tx: &mut rune::Tx| {
                if let Some(chat) = s.pane_mut().chat.as_mut() {
                    chat.close_history_menu();
                }
            })
            .a11y_hidden();
        root = root.child(scrim);
        let menu = crate::ui::chat::dropdown::chat_history(chat, &k);
        root = root.child(k.elevate(menu, &k.elevation.floating));
    }
    if s.plugin_panel.is_some() {
        let (width, height) = cx.window_size();
        let panel = plugin_panel(s, &k, width, height);
        root = root.child(k.elevate(panel, &k.elevation.floating));
    }
    if s.plugin_modal.is_some() {
        let (width, height) = cx.window_size();
        let modal = plugin_modal(s, &k, width, height);
        root = root.child(k.elevate(modal, &k.elevation.floating));
    }
    let overlays = if let Some((seq, msg, _, error)) = &s.notice {
        let glyph = if *error {
            k.glyph.circle_x
        } else {
            k.glyph.check
        };
        let color = if *error {
            k.c.danger.fg
        } else {
            k.c.icon_muted
        };
        let mut toast = Toast::new(format!("notice-{seq}"), msg.clone())
            .width(260.0)
            .wrap_title(true)
            .lead(icon(glyph, k.text_size(15.0)).color(color));
        if *error {
            toast = toast.role("alert");
        }
        vec![
            ToastRegion::new()
                .pin(None, Some(16.0), Some(16.0), None)
                .toast(toast.build(&k))
                .build(&k),
        ]
    } else {
        Vec::new()
    };
    let solid = s.config.solid_window || cx.system_reduced_transparency();
    crate::config::theme::window_surface(rune_kit::root(root, overlays), pal.sidebar_bg, solid)
}
