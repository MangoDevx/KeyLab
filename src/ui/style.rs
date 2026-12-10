//! Shared visual building blocks so every screen has the same look: cards, section
//! headers, selectable tiles, segmented controls and small badges.

#[allow(unused_imports)]
use gpui_kit::component::StyledExt as _;
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
#[allow(unused_imports)]
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

/// Monospace family for codes like `KC_ESC`.
pub const MONO: &str = "Consolas";

/// A rounded, bordered surface.
pub fn card(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .gap_4()
        .p_5()
        .rounded_xl()
        .border_1()
        .border_color(theme.border)
        .bg(theme.group_box)
}

/// A card nested inside another card.
pub fn inset(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .gap_3()
        .p_4()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.background.opacity(0.55))
}

/// Title + optional subtitle at the top of a card, with room for actions on the right.
pub fn header(title: impl Into<SharedString>, subtitle: Option<&str>, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex().gap_4().items_start().justify_between().child(
        v_flex()
            .gap_0p5()
            .min_w_0()
            .child(div().text_lg().font_semibold().child(title.into()))
            .when_some(subtitle.map(str::to_string), |el, s| {
                el.child(div().text_sm().text_color(theme.muted_foreground).child(s))
            }),
    )
}

/// Small uppercase label used above groups ("COLOR", "EFFECT MODE").
pub fn eyebrow(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .font_semibold()
        .text_color(cx.theme().muted_foreground)
        .child(text.into().to_uppercase())
}

/// A round status dot.
pub fn dot(color: Hsla) -> Div {
    div().size(px(8.)).rounded_full().bg(color).flex_shrink_0()
}

/// A compact monospace tag, e.g. `VIA 12` or `1000 Hz`.
pub fn badge(text: impl Into<SharedString>, accent: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let color = if accent {
        theme.primary
    } else {
        theme.muted_foreground
    };
    div()
        .px_1p5()
        .py_0p5()
        .rounded_md()
        .border_1()
        .border_color(color.opacity(0.35))
        .bg(color.opacity(0.08))
        .text_color(color)
        .text_xs()
        .font_family(MONO)
        .child(text.into())
}

/// A pill with a coloured dot, used for contextual hints at the top of a page.
pub fn hint(text: impl Into<SharedString>, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .gap_2()
        .items_center()
        .px_3()
        .py_1p5()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.group_box)
        .text_sm()
        .text_color(theme.muted_foreground)
        .child(dot(theme.primary))
        .child(text.into())
}

/// A selectable card: title, optional subtitle, accent outline when selected.
pub fn tile(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    subtitle: Option<SharedString>,
    selected: bool,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let (border, bg) = if selected {
        (theme.primary, theme.primary.opacity(0.10))
    } else {
        (theme.border, theme.secondary)
    };
    let hover = theme.primary.opacity(0.6);
    v_flex()
        .id(id.into())
        .gap_0p5()
        .px_3()
        .py_2p5()
        .rounded_lg()
        .border_1()
        .border_color(border)
        .bg(bg)
        .cursor_pointer()
        .hover(move |s| s.border_color(hover))
        .child(
            div()
                .text_sm()
                .font_semibold()
                .when(selected, |d| d.text_color(theme.primary))
                .child(title.into()),
        )
        .when_some(subtitle, |el, s| {
            el.child(div().text_xs().text_color(theme.muted_foreground).child(s))
        })
}

/// One segment of a segmented control; place several in [`segmented`].
pub fn segment(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    cx: &App,
) -> Stateful<Div> {
    let theme = cx.theme();
    let fg = if active {
        theme.primary_foreground
    } else {
        theme.muted_foreground
    };
    let hover_fg = theme.foreground;
    div()
        .id(id.into())
        .px_3()
        .py_1()
        .rounded_md()
        .text_sm()
        .font_medium()
        .text_color(fg)
        .when(active, |d| d.bg(theme.primary))
        .when(!active, |d| {
            d.cursor_pointer().hover(move |s| s.text_color(hover_fg))
        })
        .child(label.into())
}

/// Container for [`segment`]s.
pub fn segmented(cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .gap_1()
        .p_1()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.group_box)
}

/// A labelled row inside a card: label/description on the left, control on the right.
pub fn setting_row(title: impl Into<SharedString>, description: Option<&str>, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex().gap_6().items_center().justify_between().child(
        v_flex()
            .gap_0p5()
            .min_w_0()
            .flex_1()
            .child(div().text_sm().font_semibold().child(title.into()))
            .when_some(description.map(str::to_string), |el, d| {
                el.child(div().text_xs().text_color(theme.muted_foreground).child(d))
            }),
    )
}
