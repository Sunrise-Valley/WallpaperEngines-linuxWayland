// SPDX-License-Identifier: MIT
//
//! Windows Wallpaper Engine 式外壳：顶部来源标签 + 左侧内容/右侧详情 + 底部操作条。
//!
//! 尺寸对照 Windows 版 2.8.42 的实际界面校准：
//! * `clientArea` 左右/下边距 18px，详情栏固定 320px；
//! * 来源标签高 36px，下方 3px 强调色分隔线；
//! * 详情栏预览区高 260px；底部操作条右侧 95px 的确认/取消。
//!
//! 颜色仍全部取自当前 COSMIC 主题（不复制 Windows 皮肤），只复刻结构与比例。

use crate::app::{Message, Page};
use crate::we_ui;
use cosmic::iced::widget::container::Style as ContStyle;
use cosmic::iced::widget::space;
use cosmic::iced::{Alignment, Background, Border, Color, ContentFit, Length, Shadow, Vector};
use cosmic::theme::Theme as CTheme;
use cosmic::widget::{self, icon};
use cosmic::Element;

/// Windows 版 `clientArea` 的左右/下边距。
pub const CONTENT_PAD_X: f32 = 18.0;
/// 窗口 CSD 标题栏下面留一点呼吸空间（Windows 版这里还有 30px 自绘标题栏）。
pub const CONTENT_PAD_TOP: f32 = 8.0;
/// 底部留白（Windows 版 clientArea bottom: 18px）。
pub const CONTENT_PAD_BOTTOM: f32 = 8.0;
/// 右侧详情栏固定宽度（Windows 版 min/max-width: 320px）。
pub const DETAIL_W: f32 = 320.0;
/// 左侧筛选栏展开宽度：Windows 版是 230px，但中文/长标签（`Dual 7680 x 2160`、
/// `Portrait 1440 x 2560`）在那里会挤成两三行；这里加宽到 280px，并让 chip 自动换行。
pub const FILTER_W: f32 = 280.0;
/// 来源标签行高。
pub const SOURCE_ROW_H: f32 = 36.0;
/// 底部操作条高度。
pub const FOOTER_H: f32 = 42.0;

/// 扣掉左右 clientArea 边距后的内容宽度。
pub fn content_width(win_w: f32) -> f32 {
    (win_w - 2.0 * CONTENT_PAD_X).max(320.0)
}

/// 左侧主区宽度（详情栏显示时扣掉 320px）。
pub fn left_width(content_w: f32, detail: bool) -> f32 {
    (content_w - if detail { DETAIL_W } else { 0.0 }).max(240.0)
}

/// 一条来源标签（已安装 / 创意工坊 / 下载），高度与 Windows 版一致。
fn source_tab(
    page: Page,
    active: Page,
    label: &'static str,
    icon_name: &'static str,
) -> Element<'static, Message> {
    let on = page == active;
    let content = widget::row::with_capacity(2)
        .push(icon::from_name(icon_name).size(14))
        .push(widget::text(label).size(12.0))
        .spacing(6.0)
        .align_y(Alignment::Center);
    widget::button::custom(
        widget::container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_x(Alignment::Center)
            .align_y(Alignment::Center),
    )
    .class(if on {
        we_ui::filled_class()
    } else {
        we_ui::ghost_class()
    })
    .padding([0.0, 4.0])
    .height(Length::Fixed(SOURCE_ROW_H))
    .width(Length::FillPortion(1))
    .on_press_down(Message::GoPage(page))
    .into()
}

/// Windows 版顶部来源栏：三个标签占满左侧主区，右侧是设置/刷新/暂停。
///
/// 它只存在于左侧主区（详情栏从内容区顶部直接开始），与 Windows 版布局一致。
pub fn source_bar(active: Page, paused: bool) -> Element<'static, Message> {
    let tabs = widget::row::with_capacity(3)
        .push(source_tab(
            Page::Wallpapers,
            active,
            "已安装",
            "applications-graphics-symbolic",
        ))
        .push(source_tab(
            Page::Workshop,
            active,
            "创意工坊",
            "folder-download-symbolic",
        ))
        .push(source_tab(
            Page::Downloads,
            active,
            "下载",
            "cloud-download-symbolic",
        ))
        .width(Length::Fill);
    let controls = widget::row::with_capacity(4)
        .push(we_ui::icon_button(
            "设置",
            "preferences-system-symbolic",
            we_ui::ghost_class(),
            Message::GoPage(Page::Settings),
        ))
        .push(we_ui::icon_button(
            "刷新",
            "view-refresh-symbolic",
            we_ui::ghost_class(),
            Message::Refresh,
        ))
        .push(we_ui::icon_button(
            if paused { "继续" } else { "暂停" },
            if paused {
                "media-playback-start-symbolic"
            } else {
                "media-playback-pause-symbolic"
            },
            we_ui::ghost_class(),
            Message::PauseToggle,
        ))
        .push(we_ui::icon_button(
            "仅属性",
            "go-next-symbolic",
            we_ui::ghost_class(),
            Message::ToggleMini,
        ))
        .spacing(2.0)
        .align_y(Alignment::Center);
    let row = widget::row::with_capacity(2)
        .push(tabs)
        .push(controls)
        .spacing(6.0)
        .align_y(Alignment::End)
        .width(Length::Fill);
    let rule = widget::container(space::horizontal())
        .width(Length::Fill)
        .height(Length::Fixed(3.0))
        .style(|t: &CTheme| ContStyle {
            background: Some(Background::Color(t.cosmic().accent_color().into())),
            ..ContStyle::default()
        });
    widget::column::with_capacity(2)
        .push(row)
        .push(rule)
        .spacing(2.0)
        .into()
}

/// 设置页顶部的分类标签（对应 Windows 版 settingsTabs）。
pub fn settings_tabs(active: usize) -> Element<'static, Message> {
    let labels = ["性能", "通用", "音频", "指针"];
    let mut row = widget::row::with_capacity(4).spacing(2.0);
    for (i, label) in labels.iter().enumerate() {
        let on = i == active.min(labels.len() - 1);
        row = row.push(
            widget::button::custom(
                widget::container(widget::text(*label).size(12.5))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .class(if on {
                we_ui::filled_class()
            } else {
                we_ui::ghost_class()
            })
            .padding([0.0, 4.0])
            .height(Length::Fixed(SOURCE_ROW_H))
            .width(Length::FillPortion(1))
            .on_press_down(Message::SettingsTab(i)),
        );
    }
    let rule = widget::container(space::horizontal())
        .width(Length::Fill)
        .height(Length::Fixed(3.0))
        .style(|t: &CTheme| ContStyle {
            background: Some(Background::Color(t.cosmic().accent_color().into())),
            ..ContStyle::default()
        });
    widget::column::with_capacity(2)
        .push(row)
        .push(rule)
        .spacing(2.0)
        .into()
}

/// Windows 版 `groupBox`：细边框 + 标题 + 内容。设置页的每个分组用它。
pub fn group_box<'a>(
    title: &'static str,
    content: impl Into<Element<'a, Message>>,
) -> Element<'a, Message> {
    let head = widget::text(title)
        .size(12.5)
        .font(cosmic::font::semibold());
    let body = widget::column::with_capacity(2)
        .push(head)
        .push(content.into())
        .spacing(8.0);
    widget::container(body)
        .width(Length::Fill)
        .padding([10.0, 12.0])
        .style(|t: &CTheme| {
            let c = t.cosmic().primary(t.transparent);
            ContStyle {
                background: Some(Background::Color(c.base.into())),
                border: Border {
                    color: c.component.border.into(),
                    width: 1.0,
                    radius: 0.0.into(),
                },
                text_color: Some(c.on.into()),
                ..ContStyle::default()
            }
        })
        .into()
}

/// 底部操作条：左侧状态文字，右侧确认/取消（Windows 版右侧按钮 95px）。
pub fn footer<'a>(status: Element<'a, Message>, actions: Element<'a, Message>) -> Element<'a, Message> {
    let row = widget::row::with_capacity(2)
        .push(widget::container(status).width(Length::Fill).align_y(Alignment::End))
        .push(widget::container(actions).align_y(Alignment::End))
        .spacing(12.0)
        .align_y(Alignment::End)
        .width(Length::Fill)
        .height(Length::Fixed(FOOTER_H));
    widget::container(row)
        .width(Length::Fill)
        .height(Length::Fixed(FOOTER_H))
        .padding([4.0, 0.0, 0.0, 0.0])
        .into()
}

/// 底部右侧的确认/取消按钮对（Windows 版 95px 宽）。
pub fn footer_buttons(
    ok: Option<Message>,
    cancel: Option<Message>,
) -> Element<'static, Message> {
    let mut row = widget::row::with_capacity(2)
        .spacing(5.0)
        .align_y(Alignment::Center);
    if let Some(msg) = ok {
        row = row.push(
            widget::button::custom(
                widget::container(we_ui::label("确认", 12.0, we_ui::ink_on_accent()))
                    .width(Length::Fill)
                    .align_x(Alignment::Center),
            )
            .class(we_ui::filled_class())
            .padding([5.0, 8.0])
            .width(Length::Fixed(95.0))
            .on_press_down(msg),
        );
    }
    if let Some(msg) = cancel {
        row = row.push(
            widget::button::custom(
                widget::container(we_ui::label("取消", 12.0, we_ui::ink_text()))
                    .width(Length::Fill)
                    .align_x(Alignment::Center),
            )
            .class(we_ui::ghost_class())
            .padding([5.0, 8.0])
            .width(Length::Fixed(95.0))
            .on_press_down(msg),
        );
    }
    row.into()
}

/// 缩略图底部标题条（Windows 版 40px、半透明黑、居中白字）。
fn caption_style() -> impl Fn(&CTheme) -> ContStyle + Copy {
    |_t: &CTheme| ContStyle {
        background: Some(Background::Color(Color::from_rgba(0.0, 0.0, 0.0, 0.5))),
        text_color: Some(Color::from_rgb(0.78, 0.78, 0.78)),
        ..ContStyle::default()
    }
}

/// 无封面占位（方角，与 Windows 版卡片一致）。
fn placeholder_style() -> impl Fn(&CTheme) -> ContStyle + Copy {
    |t: &CTheme| {
        let c = &t.cosmic().primary(t.transparent).component;
        ContStyle {
            background: Some(Background::Color(c.base.into())),
            border: Border {
                color: c.border.into(),
                width: 1.0,
                radius: 0.0.into(),
            },
            text_color: Some(c.on.into()),
            ..ContStyle::default()
        }
    }
}

/// Windows 版 16:9 缩略图卡：方角 + 阴影 + 40px 底部标题条 + 左上状态条。
pub struct MediaCard {
    thumb: Option<widget::image::Handle>,
    placeholder: String,
    title: String,
    status: Option<(String, Color)>,
    /// 左上角的「广受好评」奖杯（PNG 资源，见 [`trophy_handle`]）。
    trophy: bool,
    selected: bool,
    w: f32,
    h: f32,
    on_press: Message,
    on_double: Option<Message>,
}

/// 奖杯 PNG（64×64，Noto Color Emoji 的 🏆 渲染后裁切）——「广受好评」角标。
/// `include_bytes!` 进二进制，运行时不依赖资源文件。
fn trophy_handle() -> widget::image::Handle {
    static H: std::sync::OnceLock<widget::image::Handle> = std::sync::OnceLock::new();
    H.get_or_init(|| {
        widget::image::Handle::from_bytes(
            include_bytes!("../../resources/icons/trophy.png").to_vec(),
        )
    })
    .clone()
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
            status: None,
            trophy: false,
            selected: false,
            w,
            h,
            on_press,
            on_double: None,
        }
    }

    /// 左上角状态条（播放中 / 已下载…）。
    pub fn status(mut self, text: impl Into<String>, color: Color) -> Self {
        self.status = Some((text.into(), color));
        self
    }

    /// 左上角奖杯角标（「广受好评」）。和状态条并排显示，奖杯在最左边。
    pub fn trophy(mut self, on: bool) -> Self {
        self.trophy = on;
        self
    }

    /// 双击（第一次按下仍会发单击消息，所以双击前已经选中）。
    pub fn on_double_click(mut self, msg: Message) -> Self {
        self.on_double = Some(msg);
        self
    }

    pub fn selected(mut self, on: bool) -> Self {
        self.selected = on;
        self
    }

    pub fn into_element<'a>(self) -> Element<'a, Message> {
        let selected = self.selected;
        let thumb: Element<'a, Message> = match self.thumb {
            Some(handle) => widget::image::Image::new(handle)
                .content_fit(ContentFit::Cover)
                .width(Length::Fixed(self.w))
                .height(Length::Fixed(self.h))
                .into(),
            None => widget::container(we_ui::label(self.placeholder, 10.5, we_ui::ink_dim()))
                .width(Length::Fixed(self.w))
                .height(Length::Fixed(self.h))
                .align_x(Alignment::Center)
                .align_y(Alignment::Center)
                .style(placeholder_style())
                .into(),
        };

        let caption = widget::container(
            widget::text(self.title)
                .size(11.0)
                .class(cosmic::theme::Text::Color(Color::from_rgb(0.78, 0.78, 0.78)))
                .width(Length::Fill)
                .align_x(Alignment::Center),
        )
        .width(Length::Fill)
        .height(Length::Fixed(40.0))
        .padding([2.0, 4.0])
        .align_y(Alignment::Center)
        .style(caption_style());
        let caption_layer = widget::container(caption)
            .width(Length::Fill)
            .height(Length::Fill)
            .align_y(cosmic::iced::alignment::Vertical::Bottom);

        // Windows 版卡片阴影：2px 2px 3px rgba(0,0,0,.4)
        let base = widget::container(thumb).style(|_t: &CTheme| ContStyle {
            shadow: Shadow {
                color: Color::from_rgba(0.0, 0.0, 0.0, 0.4),
                offset: Vector::new(2.0, 2.0),
                blur_radius: 3.0,
            },
            ..ContStyle::default()
        });
        let mut stack = cosmic::iced::widget::Stack::new()
            .push(base)
            .push(caption_layer)
            .width(Length::Fixed(self.w))
            .height(Length::Fixed(self.h));

        if self.trophy || self.status.is_some() {
            let mut badges = widget::row::with_capacity(2)
                .spacing(4.0)
                .align_y(Alignment::Center);
            if self.trophy {
                let icon = widget::image::Image::new(trophy_handle())
                    .width(Length::Fixed(20.0))
                    .height(Length::Fixed(20.0));
                badges = badges.push(
                    widget::container(icon)
                        .padding(2.0)
                        .style(|_t: &CTheme| ContStyle {
                            background: Some(Background::Color(Color::from_rgba(
                                0.0, 0.0, 0.0, 0.30,
                            ))),
                            border: Border {
                                radius: 12.0.into(),
                                ..Border::default()
                            },
                            ..ContStyle::default()
                        }),
                );
            }
            if let Some((text, color)) = &self.status {
                let pill = widget::container(we_ui::label(text.clone(), 9.0, we_ui::WHITE))
                    .padding([2.0, 5.0])
                    .style(we_ui::badge_style(Color { a: 0.9, ..*color }));
                badges = badges.push(pill);
            }
            let layer = widget::container(badges)
                .width(Length::Fill)
                .height(Length::Fill)
                .align_x(Alignment::Start)
                .align_y(cosmic::iced::alignment::Vertical::Top)
                .padding(6.0);
            stack = stack.push(layer);
        }

        // 选中 = 3px 强调色描边（Windows 版 `.selectBorder`），画在最上层。
        let border_layer = widget::container(space::horizontal())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |t: &CTheme| ContStyle {
                border: Border {
                    color: if selected {
                        t.cosmic().accent_color().into()
                    } else {
                        Color::TRANSPARENT
                    },
                    width: 3.0,
                    radius: 0.0.into(),
                },
                ..ContStyle::default()
            });
        stack = stack.push(border_layer);

        // 单击选中、双击应用：用 MouseArea（button 只有一套点击消息，且这里不需要按钮皮肤）。
        let mut area = widget::mouse_area(stack)
            .on_press(self.on_press)
            .interaction(cosmic::iced::mouse::Interaction::Pointer);
        if let Some(msg) = self.on_double {
            area = area.on_double_click(msg);
        }
        area.into()
    }
}
