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
use cosmic::iced::widget::container::Style as ContStyle;
use cosmic::iced::widget::space;
use cosmic::iced::{Alignment, Background, Border, Color, ContentFit, Length};
use cosmic::theme::Theme as CTheme;
use cosmic::widget::{self, icon};
use cosmic::Element;

/// 左侧导航栏宽度（逻辑像素）。
pub const SIDEBAR_W: f32 = 218.0;
/// 侧栏 ↔ 主内容之间的间距。
pub const SHELL_GAP: f32 = 16.0;
/// 主内容里「网格 ↔ 详情面板」之间的间距（与页面内其他横向间距一致）。
pub const BODY_GAP: f32 = 16.0;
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

/// 选中导航项左侧的强调色短条；未选中时留同样宽度的透明位，文字不跳。
fn nav_mark(selected: bool) -> Element<'static, Message> {
    widget::container(space::horizontal())
        .width(Length::Fixed(3.0))
        .height(Length::Fixed(16.0))
        .style(move |_t: &CTheme| ContStyle {
            background: Some(Background::Color(if selected {
                we_ui::ink_accent()
            } else {
                Color::TRANSPARENT
            })),
            border: Border {
                radius: 2.0.into(),
                ..Border::default()
            },
            ..ContStyle::default()
        })
        .into()
}

/// 一个导航项：图标 + 文字；选中项用容器底色，未选中透明、悬停浅底。
fn nav_item(
    label: &'static str,
    icon_name: &'static str,
    selected: bool,
    msg: Message,
) -> Element<'static, Message> {
    let content = widget::row::with_capacity(3)
        .push(nav_mark(selected))
        .push(icon::from_name(icon_name).size(16))
        .push(widget::text(label).size(13.0))
        .spacing(9.0)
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

/// 设置页的一个分区卡：标题 + 一句说明 + 内容，独立成卡（而不是一整张长表单）。
pub fn settings_section<'a>(
    title: &'static str,
    subtitle: &'static str,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let spacing = cosmic::theme::spacing();
    let head = widget::column::with_capacity(2)
        .push(
            widget::text(title)
                .size(15.0)
                .font(cosmic::font::semibold()),
        )
        .push(we_ui::label(subtitle, 11.5, we_ui::ink_dim()))
        .spacing(2.0);
    let body = widget::column::with_capacity(2)
        .push(head)
        .push(content.into())
        .spacing(12.0);
    widget::container(body)
        .width(Length::Fill)
        .padding(spacing.space_m)
        .style(we_ui::card_style)
        .into()
}

/// 缩略图底部遮罩：透明黑 + 只圆下面两角（和图片的圆角对齐）。
fn scrim_style(alpha: f32, bottom_radius: f32) -> impl Fn(&CTheme) -> ContStyle + Copy {
    move |_t: &CTheme| ContStyle {
        background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, alpha))),
        text_color: Some(we_ui::WHITE),
        border: Border {
            radius: [0.0, 0.0, bottom_radius, bottom_radius].into(),
            ..Border::default()
        },
        ..ContStyle::default()
    }
}

/// 无封面时的占位底（跟图片同一个圆角）。
fn placeholder_style(radius: f32) -> impl Fn(&CTheme) -> ContStyle + Copy {
    move |t: &CTheme| {
        let c = &t.cosmic().primary(t.transparent).component;
        ContStyle {
            background: Some(Background::Color(c.base.into())),
            border: Border {
                color: c.border.into(),
                width: 1.0,
                radius: radius.into(),
            },
            text_color: Some(c.on.into()),
            ..ContStyle::default()
        }
    }
}

/// 一张 16:9 媒体卡：圆角缩略图 + 底部遮罩标题 + 可选角标/状态标。
///
/// 缩略图的具体来源（CPU 缩放 / 网络缓存 / 占位）由调用方决定；
/// 这里只统一「卡片怎么画、怎么点」，安装页和工坊页因此长同一套样子。
pub struct MediaCard {
    thumb: Option<widget::image::Handle>,
    placeholder: String,
    title: String,
    subtitle: Option<String>,
    badge: Option<(String, Color)>,
    flag: Option<(String, Color)>,
    selected: bool,
    w: f32,
    h: f32,
    on_press: Message,
}

impl MediaCard {
    pub fn new(
        thumb: Option<widget::image::Handle>,
        placeholder: impl Into<String>,
        title: impl Into<String>,
        w: f32,
        h: f32,
        on_press: Message,
    ) -> Self {
        Self {
            thumb,
            placeholder: placeholder.into(),
            title: title.into(),
            subtitle: None,
            badge: None,
            flag: None,
            selected: false,
            w,
            h,
            on_press,
        }
    }

    /// 标题下那行小字（分辨率 / 订阅数 / 体积…）。
    pub fn subtitle(mut self, text: impl Into<String>) -> Self {
        self.subtitle = Some(text.into());
        self
    }

    /// 左上角类型角标（文字 + 底色）。
    pub fn badge(mut self, text: impl Into<String>, color: Color) -> Self {
        self.badge = Some((text.into(), color));
        self
    }

    /// 右上角状态标（正在播放 / 已下载…）。
    pub fn flag(mut self, text: impl Into<String>, color: Color) -> Self {
        self.flag = Some((text.into(), color));
        self
    }

    pub fn selected(mut self, on: bool) -> Self {
        self.selected = on;
        self
    }

    pub fn into_element<'a>(self) -> Element<'a, Message> {
        let radius = cosmic::theme::active().cosmic().radius_m()[0];
        let selected = self.selected;

        // 1) 缩略图本身带圆角（iced 的 image 支持 border_radius），
        //    这样遮罩、角标都叠在同一块圆角画布上。
        let thumb: Element<'a, Message> = match self.thumb {
            Some(handle) => widget::image::Image::new(handle)
                .content_fit(ContentFit::Cover)
                .width(Length::Fixed(self.w))
                .height(Length::Fixed(self.h))
                .border_radius(radius)
                .into(),
            None => widget::container(we_ui::label(self.placeholder, 11.0, we_ui::ink_dim()))
                .width(Length::Fixed(self.w))
                .height(Length::Fixed(self.h))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(placeholder_style(radius))
                .into(),
        };

        // 2) 底部三段遮罩：由浅到深，压住任何亮度的封面，白字都读得出来。
        let mut caption = widget::column::with_capacity(2).spacing(1.0);
        caption = caption.push(
            widget::text(self.title)
                .size(12.0)
                .font(cosmic::font::semibold())
                .class(cosmic::theme::Text::Color(we_ui::WHITE)),
        );
        if let Some(sub) = &self.subtitle {
            caption = caption.push(
                widget::text(sub.clone())
                    .size(10.0)
                    .class(cosmic::theme::Text::Color(Color::from_rgba(
                        1.0, 1.0, 1.0, 0.74,
                    ))),
            );
        }
        let bar = widget::container(caption)
            .width(Length::Fill)
            .padding([2.0, 10.0, 8.0, 10.0])
            .align_x(Alignment::Start)
            .style(scrim_style(0.62, radius));
        let fade_hi = widget::container(space::horizontal())
            .width(Length::Fill)
            .height(Length::Fixed(10.0))
            .style(scrim_style(0.10, 0.0));
        let fade_lo = widget::container(space::horizontal())
            .width(Length::Fill)
            .height(Length::Fixed(10.0))
            .style(scrim_style(0.26, 0.0));
        let bottom = widget::column::with_capacity(3)
            .push(fade_hi)
            .push(fade_lo)
            .push(bar)
            .width(Length::Fill);
        let bottom_layer = widget::container(bottom)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(cosmic::iced::alignment::Vertical::Bottom);

        let mut stack = cosmic::iced::widget::Stack::new()
            .push(thumb)
            .push(bottom_layer)
            .width(Length::Fixed(self.w))
            .height(Length::Fixed(self.h))
            .clip(true);

        // 3) 左上类型角标 / 右上状态标
        if let Some((text, color)) = &self.badge {
            let pill = widget::container(we_ui::label(text.clone(), 9.5, we_ui::WHITE))
                .padding([2.0, 6.0])
                .style(we_ui::badge_style(Color { a: 0.92, ..*color }));
            let layer = widget::container(pill)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Start)
                .align_y(cosmic::iced::alignment::Vertical::Top)
                .padding(8.0);
            stack = stack.push(layer);
        }
        if let Some((text, color)) = &self.flag {
            let pill = widget::container(we_ui::label(text.clone(), 9.5, we_ui::WHITE))
                .padding([2.0, 6.0])
                .style(we_ui::badge_style(Color { a: 0.92, ..*color }));
            let layer = widget::container(pill)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::End)
                .align_y(cosmic::iced::alignment::Vertical::Top)
                .padding(8.0);
            stack = stack.push(layer);
        }

        // 4) 选中 = 强调色描边；未选中 = 主题的细描边
        let framed = widget::container(stack).style(move |t: &CTheme| ContStyle {
            border: Border {
                color: if selected {
                    t.cosmic().accent_color().into()
                } else {
                    t.cosmic().primary(t.transparent).component.border.into()
                },
                width: if selected { 2.0 } else { 1.0 },
                radius: (radius + 1.0).into(),
            },
            ..ContStyle::default()
        });

        widget::button::custom(framed)
            .class(we_ui::bare_class())
            .padding(0)
            .width(Length::Fixed(self.w))
            .on_press_down(self.on_press)
            .into()
    }
}
