// SPDX-License-Identifier: MIT
//
//! 新版界面外壳：左侧导航 + 页面头部 + 内容/详情双栏 + 底部状态条。
//!
//! 这一层只负责「页面长什么样」，业务状态仍由 `app.rs` 的 `AppModel` 提供。
//! 目的：
//! * 把外壳从 `app.rs` 里拆出来，后续页面改版不必再往 9k 行文件里堆；
//! * 统一间距/字号/容器样式，避免每页各写一套；
//! * 用 COSMIC 原生的导航与容器质感，而不是顶部一排自制标签。

use crate::app::{ContextPage, Message, Page};
use crate::we_ui;
use cosmic::iced::widget::space;
use cosmic::iced::{Alignment, Length};
use cosmic::widget::{self, icon};
use cosmic::Element;

/// 左侧导航栏宽度（逻辑像素）。
pub const SIDEBAR_W: f32 = 218.0;
/// 侧栏 ↔ 主内容之间的间距。
pub const SHELL_GAP: f32 = 16.0;
/// 窗口最外层内边距（固定值，供网格宽度计算与 `view()` 的 padding 共用）。
pub const SHELL_PAD: f32 = 16.0;

/// 扣掉侧栏、间距与外层 padding 后，主内容区真正可用的宽度。
/// 网格列数 / 面板宽度 / 详情预览尺寸都必须用它，而不是整个窗口宽度。
pub fn content_width(win_w: f32) -> f32 {
    (win_w - SIDEBAR_W - SHELL_GAP - 2.0 * SHELL_PAD).max(180.0)
}

/// 固定高度的空白（列的 `spacing` 在 compact 主题下会变小，这里独占一行保证间距）。
fn gap(h: f32) -> Element<'static, Message> {
    widget::container(space::vertical())
        .width(Length::Fill)
        .height(Length::Fixed(h))
        .into()
}

/// 侧栏品牌行：应用图标 + 名称 + 版本。
fn brand() -> Element<'static, Message> {
    let icon = widget::icon::from_svg_bytes(crate::app::APP_ICON)
        .icon()
        .size(30);
    let text = widget::column::with_capacity(2)
        .push(
            widget::text("Wallpaper Hub")
                .size(15.0)
                .font(cosmic::font::semibold()),
        )
        .push(we_ui::label(
            concat!("v", env!("CARGO_PKG_VERSION")),
            11.0,
            we_ui::ink_dim(),
        ))
        .spacing(1.0);
    widget::row::with_capacity(2)
        .push(Element::from(icon))
        .push(text)
        .spacing(10.0)
        .align_y(Alignment::Center)
        .padding([2.0, 4.0])
        .into()
}

/// 一个导航项：图标 + 文字；选中项用容器底色，未选中透明、悬停浅底。
fn nav_item(
    label: &'static str,
    icon_name: &'static str,
    selected: bool,
    msg: Message,
) -> Element<'static, Message> {
    let content = widget::row::with_capacity(2)
        .push(icon::from_name(icon_name).size(16))
        .push(widget::text(label).size(13.0))
        .spacing(10.0)
        .align_y(Alignment::Center);
    widget::button::custom(content)
        .class(if selected {
            we_ui::gray_class()
        } else {
            we_ui::bare_class()
        })
        .padding([8.0, 10.0])
        .width(Length::Fill)
        .on_press_down(msg)
        .into()
}

/// 内核状态卡（侧栏底部）：圆点 + 一句话。
fn kernel_chip(ready: bool, text: &str) -> Element<'static, Message> {
    let dot = if ready {
        we_ui::color_dot(8.0, 0.35, 0.78, 0.45)
    } else {
        we_ui::color_dot(8.0, 0.85, 0.55, 0.25)
    };
    let line = widget::row::with_capacity(2)
        .push(dot)
        .push(we_ui::label(text.to_string(), 11.5, we_ui::ink_dim()))
        .spacing(8.0)
        .align_y(Alignment::Center);
    widget::container(line)
        .width(Length::Fill)
        .padding([8.0, 6.0])
        .style(we_ui::chip_style)
        .into()
}

/// 左侧导航栏。
///
/// `active` = 当前页；`kernel_ready`/`kernel_text` 由 `AppModel` 给出
/// （就绪 = 已连上自研内核；启动中/失败都会显示对应的短句）。
pub fn sidebar(active: Page, kernel_ready: bool, kernel_text: &str) -> Element<'static, Message> {
    let spacing = cosmic::theme::spacing();
    let mut nav = widget::column::with_capacity(10).spacing(2.0);
    nav = nav.push(brand()).push(gap(12.0));

    for (page, label, icon_name) in [
        (Page::Wallpapers, "已安装", "applications-graphics-symbolic"),
        (Page::Discover, "发现", "system-search-symbolic"),
        (Page::Workshop, "创意工坊", "folder-download-symbolic"),
    ] {
        nav = nav.push(nav_item(label, icon_name, page == active, Message::GoPage(page)));
    }

    nav = nav
        .push(gap(6.0))
        .push(we_ui::divider())
        .push(gap(6.0))
        .push(nav_item(
            "设置",
            "preferences-system-symbolic",
            active == Page::Settings,
            Message::GoPage(Page::Settings),
        ))
        .push(nav_item(
            "关于",
            "help-about-symbolic",
            false,
            Message::ToggleContextPage(ContextPage::About),
        ))
        // 底部：状态卡推到最下面
        .push(
            widget::container(space::vertical())
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .push(kernel_chip(kernel_ready, kernel_text));

    widget::container(nav)
        .width(Length::Fixed(SIDEBAR_W))
        .height(Length::Fill)
        .padding(spacing.space_s)
        .style(we_ui::panel_style)
        .into()
}

/// 页面头部：左侧标题 + 副标题，右侧动作区。
pub fn page_header<'a>(
    title: &'static str,
    subtitle: &'static str,
    actions: Element<'a, Message>,
) -> Element<'a, Message> {
    let titles = widget::column::with_capacity(2)
        .push(
            widget::text(title)
                .size(25.0)
                .font(cosmic::font::semibold()),
        )
        .push(we_ui::label(subtitle, 12.5, we_ui::ink_dim()))
        .spacing(3.0);
    widget::row::with_capacity(2)
        .push(titles)
        .push(
            widget::container(actions)
                .width(Length::Fill)
                .align_x(cosmic::iced::alignment::Horizontal::Right),
        )
        .spacing(12.0)
        .align_y(Alignment::Center)
        .width(Length::Fill)
        .into()
}

/// 统一的「面板卡片」容器：详情面板/空状态/设置分区都用它，保证圆角与内边距一致。
pub fn panel<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let spacing = cosmic::theme::spacing();
    widget::container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .padding(spacing.space_m)
        .style(we_ui::panel_style)
        .into()
}
