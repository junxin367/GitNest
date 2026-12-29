#![allow(dead_code)]

use crate::icons::icon_check;
use crate::menu_popover::{
    MENU_SURFACE_WIDTH_PX, gitnest_menu_popover, menu_heading, menu_separator,
};
use crate::theme::GitNestPalette;
use gpui_kit::base::{A11yDisabledExt as _, TestSupportExt as _};
use gpui_kit::component::{
    Icon, IconName, Sizable as _,
    popover::{Popover, PopoverState},
    scroll::ScrollableElement as _,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

const MAX_NON_SCROLL_ITEMS: usize = 16;
type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type CustomRenderFn = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

#[derive(Clone)]
pub enum GnMenuItem {
    Separator,
    Label(SharedString),
    Item {
        icon: Option<Icon>,
        leading_el: Option<CustomRenderFn>,
        label: SharedString,
        disabled: bool,
        checked: bool,
        danger: bool,
        is_external_link: bool,
        handler: Option<ClickHandler>,
    },
    ElementItem {
        icon: Option<Icon>,
        disabled: bool,
        checked: bool,
        danger: bool,
        render: CustomRenderFn,
        handler: Option<ClickHandler>,
    },
    Submenu {
        icon: Option<Icon>,
        label: SharedString,
        disabled: bool,
        menu: Entity<GnMenu>,
    },
}

impl FluentBuilder for GnMenuItem {}

impl GnMenuItem {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self::Item {
            icon: None,
            leading_el: None,
            label: label.into(),
            disabled: false,
            checked: false,
            danger: false,
            is_external_link: false,
            handler: None,
        }
    }

    pub fn with_leading(
        leading: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
        label: impl Into<SharedString>,
    ) -> Self {
        Self::Item {
            icon: None,
            leading_el: Some(Rc::new(leading)),
            label: label.into(),
            disabled: false,
            checked: false,
            danger: false,
            is_external_link: false,
            handler: None,
        }
    }

    pub fn element<F, E>(builder: F) -> Self
    where
        F: Fn(&mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        Self::ElementItem {
            icon: None,
            disabled: false,
            checked: false,
            danger: false,
            render: Rc::new(move |window, cx| builder(window, cx).into_any_element()),
            handler: None,
        }
    }

    pub fn separator() -> Self {
        Self::Separator
    }

    pub fn label(text: impl Into<SharedString>) -> Self {
        Self::Label(text.into())
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        let ic = Some(icon.into());
        match &mut self {
            Self::Item { icon: slot, .. }
            | Self::ElementItem { icon: slot, .. }
            | Self::Submenu { icon: slot, .. } => *slot = ic,
            Self::Separator | Self::Label(_) => {}
        }
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        match &mut self {
            Self::Item { disabled: d, .. }
            | Self::ElementItem { disabled: d, .. }
            | Self::Submenu { disabled: d, .. } => *d = disabled,
            Self::Separator | Self::Label(_) => {}
        }
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        match &mut self {
            Self::Item { checked: c, .. } | Self::ElementItem { checked: c, .. } => *c = checked,
            _ => {}
        }
        self
    }

    pub fn danger(mut self) -> Self {
        match &mut self {
            Self::Item { danger: d, .. } | Self::ElementItem { danger: d, .. } => *d = true,
            _ => {}
        }
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        let rc: ClickHandler = Rc::new(handler);
        match &mut self {
            Self::Item { handler: h, .. } | Self::ElementItem { handler: h, .. } => *h = Some(rc),
            _ => {}
        }
        self
    }

    fn is_separator(&self) -> bool {
        matches!(self, Self::Separator)
    }

    fn is_clickable(&self) -> bool {
        match self {
            Self::Item { disabled, .. }
            | Self::ElementItem { disabled, .. }
            | Self::Submenu { disabled, .. } => !*disabled,
            Self::Separator | Self::Label(_) => false,
        }
    }
}

pub struct GnMenu {
    focus_handle: FocusHandle,
    items: Vec<GnMenuItem>,
    selected_ix: Option<usize>,
    min_width: Pixels,
    max_width: Pixels,
    priority: usize,
    parent_menu: Option<WeakEntity<GnMenu>>,
    previous_focus: Option<FocusHandle>,
    painted_bounds: Rc<Cell<Bounds<Pixels>>>,
    scroll_handle: ScrollHandle,
}

impl FluentBuilder for GnMenu {}
impl EventEmitter<DismissEvent> for GnMenu {}

impl Focusable for GnMenu {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl GnMenu {
    pub fn build(
        window: &mut Window,
        cx: &mut App,
        f: impl FnOnce(Self, &mut Window, &mut Context<Self>) -> Self,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let menu = Self::new_inner(cx);
            f(menu, window, cx)
        })
    }

    fn new_inner(cx: &mut Context<Self>) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            items: Vec::new(),
            selected_ix: None,
            min_width: px(MENU_SURFACE_WIDTH_PX),
            max_width: px(300.),
            priority: 120,
            parent_menu: None,
            previous_focus: None,
            painted_bounds: Rc::new(Cell::new(Bounds::default())),
            scroll_handle: ScrollHandle::new(),
        }
    }

    pub fn min_w(mut self, width: impl Into<Pixels>) -> Self {
        let w = width.into();
        self.min_width = w;
        if self.max_width < w {
            self.max_width = w;
        }
        self
    }

    pub fn max_w(mut self, width: impl Into<Pixels>) -> Self {
        self.max_width = width.into();
        self
    }

    pub fn item(mut self, item: GnMenuItem) -> Self {
        self.items.push(item);
        self
    }

    pub fn separator(mut self) -> Self {
        self.items.push(GnMenuItem::Separator);
        self
    }

    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.items.push(GnMenuItem::Label(label.into()));
        self
    }

    pub fn link_with_icon(
        mut self,
        label: impl Into<SharedString>,
        icon: impl Into<Icon>,
        url: impl Into<String>,
    ) -> Self {
        let target_url = url.into();
        self.items.push(GnMenuItem::Item {
            icon: Some(icon.into()),
            leading_el: None,
            label: label.into(),
            disabled: false,
            checked: false,
            danger: false,
            is_external_link: true,
            handler: Some(Rc::new(move |_, _, cx| {
                cx.open_url(&target_url);
            })),
        });
        self
    }

    pub fn submenu(
        self,
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(GnMenu, &mut Window, &mut Context<GnMenu>) -> GnMenu + 'static,
    ) -> Self {
        self.submenu_with_icon(None, label, window, cx, f)
    }

    pub fn submenu_with_icon(
        mut self,
        icon: Option<Icon>,
        label: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl Fn(GnMenu, &mut Window, &mut Context<GnMenu>) -> GnMenu + 'static,
    ) -> Self {
        let parent_weak = cx.entity().downgrade();
        let next_prio = self.priority + 2;
        let child = GnMenu::build(window, cx, |mut sub, window, cx| {
            sub.parent_menu = Some(parent_weak);
            sub.priority = next_prio;
            f(sub, window, cx)
        });
        self.items.push(GnMenuItem::Submenu {
            icon,
            label: label.into(),
            disabled: false,
            menu: child,
        });
        self
    }

    pub fn is_empty(&self) -> bool {
        !self.items.iter().any(|i| !i.is_separator())
    }

    fn visible_indexed_items(&self) -> Vec<(usize, GnMenuItem)> {
        let mut out: Vec<(usize, GnMenuItem)> = Vec::with_capacity(self.items.len());
        for (ix, item) in self.items.iter().enumerate() {
            if item.is_separator() && out.last().is_none_or(|(_, prev)| prev.is_separator()) {
                continue;
            }
            out.push((ix, item.clone()));
        }
        if out.last().is_some_and(|(_, last)| last.is_separator()) {
            out.pop();
        }
        out
    }

    fn active_submenu(&self) -> Option<Entity<GnMenu>> {
        let ix = self.selected_ix?;
        match self.items.get(ix) {
            Some(GnMenuItem::Submenu {
                disabled: false,
                menu,
                ..
            }) => Some(menu.clone()),
            _ => None,
        }
    }

    fn dismiss_chain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.selected_ix = None;
        cx.emit(DismissEvent);
        let focus_moved =
            window.focused(cx).is_some() && !self.focus_handle.contains_focused(window, cx);
        if !focus_moved && let Some(prev) = self.previous_focus.as_ref() {
            window.focus(prev, cx);
        }
        if let Some(parent) = self.parent_menu.clone() {
            let _ = parent.update(cx, |p, cx| p.dismiss_chain(window, cx));
        }
    }

    fn on_mouse_down_out(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(parent) = self.parent_menu.as_ref().and_then(WeakEntity::upgrade)
            && parent.read(cx).painted_bounds.get().contains(&ev.position)
        {
            return;
        }
        if self.active_submenu().is_some() {
            return;
        }
        self.dismiss_chain(window, cx);
    }

    fn activate_index(
        &mut self,
        ix: usize,
        ev: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.items.get(ix).cloned() else {
            return;
        };
        if !item.is_clickable() {
            return;
        }
        match item {
            GnMenuItem::Item { handler, .. } | GnMenuItem::ElementItem { handler, .. } => {
                if let Some(h) = handler {
                    h(ev, window, cx);
                }
                self.dismiss_chain(window, cx);
            }
            GnMenuItem::Submenu { menu, .. } => {
                self.selected_ix = Some(ix);
                menu.update(cx, |sub, cx| {
                    sub.selected_ix = sub
                        .items
                        .iter()
                        .enumerate()
                        .find(|(_, i)| i.is_clickable())
                        .map(|(k, _)| k);
                    window.focus(&sub.focus_handle, cx);
                    cx.notify();
                });
                cx.notify();
            }
            GnMenuItem::Separator | GnMenuItem::Label(_) => {}
        }
    }

    fn step_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let clickable: Vec<usize> = self
            .visible_indexed_items()
            .into_iter()
            .filter_map(|(ix, item)| item.is_clickable().then_some(ix))
            .collect();
        if clickable.is_empty() {
            return;
        }
        let next = match self
            .selected_ix
            .and_then(|cur| clickable.iter().position(|&x| x == cur))
        {
            Some(pos) => {
                let n = (pos as isize + delta).rem_euclid(clickable.len() as isize) as usize;
                clickable[n]
            }
            None => {
                if delta >= 0 {
                    clickable[0]
                } else {
                    *clickable.last().unwrap()
                }
            }
        };
        self.selected_ix = Some(next);
        self.scroll_handle.scroll_to_item(next);
        cx.notify();
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        if key.eq_ignore_ascii_case("escape") {
            cx.stop_propagation();
            if let Some(parent) = self.parent_menu.as_ref().and_then(WeakEntity::upgrade) {
                self.selected_ix = None;
                parent.update(cx, |p, cx| {
                    window.focus(&p.focus_handle, cx);
                    cx.notify();
                });
            } else {
                self.dismiss_chain(window, cx);
            }
        } else if key.eq_ignore_ascii_case("down") || key.eq_ignore_ascii_case("arrowdown") {
            cx.stop_propagation();
            self.step_selection(1, cx);
        } else if key.eq_ignore_ascii_case("up") || key.eq_ignore_ascii_case("arrowup") {
            cx.stop_propagation();
            self.step_selection(-1, cx);
        } else if key.eq_ignore_ascii_case("right") || key.eq_ignore_ascii_case("arrowright") {
            if let Some(ix) = self.selected_ix
                && matches!(
                    self.items.get(ix),
                    Some(GnMenuItem::Submenu {
                        disabled: false,
                        ..
                    })
                )
            {
                cx.stop_propagation();
                self.activate_index(ix, &ClickEvent::default(), window, cx);
            }
        } else if key.eq_ignore_ascii_case("left") || key.eq_ignore_ascii_case("arrowleft") {
            if let Some(parent) = self.parent_menu.as_ref().and_then(WeakEntity::upgrade) {
                cx.stop_propagation();
                self.selected_ix = None;
                parent.update(cx, |p, cx| {
                    window.focus(&p.focus_handle, cx);
                    cx.notify();
                });
            }
        } else if key.eq_ignore_ascii_case("enter")
            && let Some(ix) = self.selected_ix
        {
            cx.stop_propagation();
            self.activate_index(ix, &ClickEvent::default(), window, cx);
        }
    }

    fn render_row(
        &self,
        ix: usize,
        item: GnMenuItem,
        p: GitNestPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        match item {
            GnMenuItem::Separator => menu_separator(p).into_any_element(),
            GnMenuItem::Label(title) => menu_heading(title, p).into_any_element(),
            GnMenuItem::Item {
                icon,
                leading_el,
                label,
                disabled,
                checked,
                danger,
                is_external_link,
                ..
            } => {
                let leading = leading_el
                    .map(|f| f(window, cx))
                    .or_else(|| icon.map(|ic| ic.with_size(px(14.)).into_any_element()));
                let trailing = if checked {
                    Some(
                        div()
                            .text_color(p.accent)
                            .child(icon_check().xsmall())
                            .into_any_element(),
                    )
                } else if is_external_link {
                    Some(
                        Icon::new(IconName::ExternalLink)
                            .xsmall()
                            .text_color(p.muted)
                            .into_any_element(),
                    )
                } else {
                    None
                };
                self.wrap_interactive_row(
                    ix,
                    label.clone(),
                    leading,
                    div().text_xs().truncate().child(label).into_any_element(),
                    trailing,
                    checked,
                    danger,
                    disabled,
                    None,
                    p,
                    cx,
                )
            }
            GnMenuItem::ElementItem {
                icon,
                disabled,
                checked,
                danger,
                render,
                ..
            } => {
                let leading = icon.map(|ic| ic.with_size(px(14.)).into_any_element());
                let body = render(window, cx);
                let trailing = checked.then(|| {
                    div()
                        .text_color(p.accent)
                        .child(icon_check().xsmall())
                        .into_any_element()
                });
                self.wrap_interactive_row(
                    ix,
                    SharedString::from("菜单项"),
                    leading,
                    div()
                        .text_xs()
                        .flex_1()
                        .min_w_0()
                        .child(body)
                        .into_any_element(),
                    trailing,
                    checked,
                    danger,
                    disabled,
                    None,
                    p,
                    cx,
                )
            }
            GnMenuItem::Submenu {
                icon,
                label,
                disabled,
                menu,
            } => {
                let leading = icon.map(|ic| ic.with_size(px(14.)).into_any_element());
                let trailing = Some(
                    Icon::new(IconName::ChevronRight)
                        .with_size(px(13.))
                        .text_color(p.muted)
                        .into_any_element(),
                );
                self.wrap_interactive_row(
                    ix,
                    label.clone(),
                    leading,
                    div().text_xs().truncate().child(label).into_any_element(),
                    trailing,
                    false,
                    false,
                    disabled,
                    Some(menu),
                    p,
                    cx,
                )
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn wrap_interactive_row(
        &self,
        ix: usize,
        aria: SharedString,
        leading: Option<AnyElement>,
        content: AnyElement,
        trailing: Option<AnyElement>,
        checked: bool,
        danger: bool,
        disabled: bool,
        submenu_opt: Option<Entity<GnMenu>>,
        p: GitNestPalette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self.selected_ix == Some(ix) && !disabled;
        let is_submenu = submenu_opt.is_some();
        let fg = if disabled {
            p.text_disabled
        } else if danger {
            p.red
        } else if active || checked {
            p.text
        } else {
            p.text_soft
        };
        let bg = if disabled {
            transparent_black()
        } else if active {
            if danger { p.red_soft } else { p.surface_hover }
        } else if checked {
            p.accent_soft
        } else {
            transparent_black()
        };
        let sub_prio = self.priority + 2;

        div()
            .id(("gn-ctx-item", ix))
            .test_support()
            .role(Role::MenuItem)
            .aria_label(aria)
            .relative()
            .min_h(px(32.))
            .w_full()
            .px_2()
            .rounded(px(8.))
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .bg(bg)
            .text_color(fg)
            .when(disabled, |el| el.opacity(0.56).cursor_not_allowed())
            .when(!disabled, |el| {
                let el = el.cursor_pointer();
                let el = if danger {
                    el.hover(|s| s.bg(p.red_soft).text_color(p.red))
                } else if checked {
                    el.hover(|s| s.bg(p.accent_soft).text_color(p.text))
                } else {
                    el.hover(|s| s.bg(p.surface_hover).text_color(p.text))
                };
                el.on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
                    if *hovered {
                        if this.selected_ix != Some(ix)
                            && let Some(sub) = this.active_submenu()
                            && sub.focus_handle(cx).contains_focused(window, cx)
                        {
                            window.focus(&this.focus_handle, cx);
                        }
                        this.selected_ix = Some(ix);
                        cx.notify();
                    } else if !is_submenu && this.selected_ix == Some(ix) {
                        this.selected_ix = None;
                        cx.notify();
                    }
                }))
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(cx.listener(move |this, ev, window, cx| {
                    cx.stop_propagation();
                    window.prevent_default();
                    this.activate_index(ix, ev, window, cx);
                }))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .when_some(leading, |el, ic| {
                        el.child(
                            div()
                                .w(px(20.))
                                .h(px(20.))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(ic),
                        )
                    })
                    .child(content),
            )
            .when_some(trailing, |el, tr| {
                el.child(
                    div()
                        .w(px(16.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(tr),
                )
            })
            .when_some(submenu_opt.filter(|_| active), |el, sub_menu| {
                el.child(
                    canvas(
                        move |item_bounds, window, cx| {
                            let sub_w = f32::from(sub_menu.read(cx).min_width);
                            let vp_w = f32::from(window.viewport_size().width);
                            let fits_right = f32::from(item_bounds.right()) + sub_w + 12.0 <= vp_w;
                            let (pos, anchor) = if fits_right {
                                (
                                    point(item_bounds.right() + px(4.), item_bounds.top() - px(8.)),
                                    Anchor::TopLeft,
                                )
                            } else {
                                (
                                    point(
                                        (item_bounds.left() - px(4.)).max(px(8.)),
                                        item_bounds.top() - px(8.),
                                    ),
                                    Anchor::TopRight,
                                )
                            };
                            let mut sub_el = deferred(
                                anchored()
                                    .position(pos)
                                    .anchor(anchor)
                                    .snap_to_window_with_margin(px(8.))
                                    .child(
                                        div()
                                            .id("gn-submenu-layer")
                                            .occlude()
                                            .child(sub_menu.clone()),
                                    ),
                            )
                            .with_priority(sub_prio)
                            .into_any_element();
                            sub_el.prepaint_as_root(
                                item_bounds.origin,
                                AvailableSpace::min_size(),
                                window,
                                cx,
                            );
                            sub_el
                        },
                        |_, mut sub_el, window, cx| sub_el.paint(window, cx),
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
                )
            })
            .a11y_disabled(disabled)
            .into_any_element()
    }
}

impl Render for GnMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let visible = self.visible_indexed_items();
        let scrollable = visible.len() > MAX_NON_SCROLL_ITEMS;
        let max_h = (window.viewport_size().height * 0.72).max(px(220.));
        let bounds_cell = self.painted_bounds.clone();
        let rows: Vec<AnyElement> = visible
            .into_iter()
            .map(|(ix, item)| self.render_row(ix, item, p, window, cx))
            .collect();

        div()
            .id("gn-unified-popup-menu")
            .test_support()
            .role(Role::Menu)
            .relative()
            .occlude()
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down_out(cx.listener(Self::on_mouse_down_out))
            .min_w(self.min_width)
            .max_w(self.max_width)
            .p_2()
            .rounded(px(12.))
            .bg(p.surface)
            .border_1()
            .border_color(p.border)
            .shadow_lg()
            .child(
                canvas(move |b, _, _| bounds_cell.set(b), |_, _, _, _| {})
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            )
            .child({
                let list = div()
                    .id("gn-unified-popup-items")
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .w_full()
                    .children(rows);
                if scrollable {
                    list.max_h(max_h)
                        .track_scroll(&self.scroll_handle)
                        .overflow_y_scrollbar()
                        .into_any_element()
                } else {
                    list.into_any_element()
                }
            })
    }
}

type GnMenuBuilder = dyn Fn(GnMenu, &mut Window, &mut Context<GnMenu>) -> GnMenu;

struct GnContextSharedState {
    menu_view: Option<Entity<GnMenu>>,
    open: bool,
    position: Point<Pixels>,
    _sub: Option<Subscription>,
}

impl Default for GnContextSharedState {
    fn default() -> Self {
        Self {
            menu_view: None,
            open: false,
            position: Point::default(),
            _sub: None,
        }
    }
}

pub struct GnContextLayoutState {
    element: Option<AnyElement>,
    draws_menu: Rc<Cell<bool>>,
    shared: Rc<RefCell<GnContextSharedState>>,
}

impl Default for GnContextLayoutState {
    fn default() -> Self {
        Self {
            element: None,
            draws_menu: Rc::new(Cell::new(false)),
            shared: Rc::new(RefCell::new(GnContextSharedState::default())),
        }
    }
}

struct DeferredGnMenu {
    draws: Rc<Cell<bool>>,
    menu_view: Entity<GnMenu>,
    position: Point<Pixels>,
    painted: Option<AnyElement>,
}

impl Element for DeferredGnMenu {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if !self.draws.get() {
            return;
        }
        let blocker = div()
            .w(window.bounds().size.width)
            .h(window.bounds().size.height)
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(
                anchored()
                    .position(self.position)
                    .anchor(Anchor::TopLeft)
                    .snap_to_window_with_margin(px(8.))
                    .child(self.menu_view.clone()),
            );
        let mut el = deferred(anchored().child(blocker))
            .with_priority(120)
            .into_any();
        el.prepaint_as_root(bounds.origin, window.viewport_size().into(), window, cx);
        self.painted = Some(el);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(el) = &mut self.painted {
            el.paint(window, cx);
        }
    }
}

pub struct GnContextMenu<E: ParentElement + Styled + Sized> {
    id: ElementId,
    element: Option<E>,
    builder: Option<Rc<GnMenuBuilder>>,
    _ignore_style: StyleRefinement,
}

impl<E: ParentElement + Styled> ParentElement for GnContextMenu<E> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        if let Some(el) = &mut self.element {
            el.extend(elements);
        }
    }
}

impl<E: ParentElement + Styled> Styled for GnContextMenu<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        if let Some(el) = &mut self.element {
            el.style()
        } else {
            &mut self._ignore_style
        }
    }
}

impl<E: ParentElement + Styled + IntoElement + 'static> Element for GnContextMenu<E> {
    type RequestLayoutState = GnContextLayoutState;
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        window.with_optional_element_state::<GnContextLayoutState, _>(id, |prev, window| {
            let state = prev.flatten().unwrap_or_default();
            let (position, open, menu_opt) = {
                let s = state.shared.borrow();
                (s.position, s.open, s.menu_view.clone())
            };
            let draws_menu = Rc::new(Cell::new(false));
            let deferred_layer =
                menu_opt
                    .filter(|m| open && !m.read(cx).is_empty())
                    .map(|menu_view| DeferredGnMenu {
                        draws: draws_menu.clone(),
                        menu_view,
                        position,
                        painted: None,
                    });
            let mut inner = self
                .element
                .take()
                .expect("GnContextMenu inner element")
                .children(deferred_layer)
                .into_any_element();
            let layout_id = inner.request_layout(window, cx);
            let next_state = GnContextLayoutState {
                element: Some(inner),
                draws_menu,
                shared: state.shared,
            };
            (
                (
                    layout_id,
                    GnContextLayoutState {
                        element: next_state.element,
                        draws_menu: next_state.draws_menu.clone(),
                        shared: next_state.shared.clone(),
                    },
                ),
                Some(GnContextLayoutState {
                    element: None,
                    draws_menu: next_state.draws_menu,
                    shared: next_state.shared,
                }),
            )
        })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let pos = layout.shared.borrow().position;
        layout.draws_menu.set(bounds.contains(&pos));
        if let Some(el) = &mut layout.element {
            el.prepaint(window, cx);
        }
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        hitbox: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let shared = layout.shared.clone();
        let builder_opt = self.builder.clone();
        let hb = hitbox.clone();

        // 在子元素 paint 之前注册冒泡监听，保证嵌套右键目标（如提交行内的分支标签胶囊）优先由最内层拦截
        window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
            if phase.bubble() && ev.button == MouseButton::Right && hb.is_hovered(window) {
                let Some(builder) = builder_opt.clone() else {
                    return;
                };
                cx.stop_propagation();
                window.prevent_default();
                let prev_focus = window.focused(cx);
                let menu = GnMenu::build(window, cx, |mut m, win, cx| {
                    m.previous_focus = prev_focus;
                    builder(m, win, cx)
                });
                if menu.read(cx).is_empty() {
                    return;
                }
                let focus = menu.read(cx).focus_handle.clone();
                let shared_sub = shared.clone();
                let sub = window.subscribe(&menu, cx, move |_, _: &DismissEvent, win, _| {
                    shared_sub.borrow_mut().open = false;
                    win.refresh();
                });
                window.focus(&focus, cx);
                {
                    let mut guard = shared.borrow_mut();
                    guard.position = ev.position;
                    guard.menu_view = Some(menu);
                    guard.open = true;
                    guard._sub = Some(sub);
                }
                window.refresh();
            }
        });

        if let Some(el) = &mut layout.element {
            el.paint(window, cx);
        }
    }
}

pub trait GnContextMenuExt: InteractiveElement + ParentElement + Styled {
    #[track_caller]
    fn context_menu(
        mut self,
        f: impl Fn(GnMenu, &mut Window, &mut Context<GnMenu>) -> GnMenu + 'static,
    ) -> GnContextMenu<Self>
    where
        Self: Sized,
    {
        let caller = std::panic::Location::caller();
        let id = self
            .interactivity()
            .element_id
            .clone()
            .map(|eid| ElementId::Name(format!("gn-ctx-menu-{eid:?}").into()))
            .unwrap_or_else(|| ElementId::CodeLocation(*caller));
        GnContextMenu {
            id,
            element: Some(self),
            builder: Some(Rc::new(f)),
            _ignore_style: StyleRefinement::default(),
        }
    }
}

impl<E: InteractiveElement + ParentElement + Styled> GnContextMenuExt for E {}

/// 统一按钮下拉菜单包装器（供标题栏「文件 / 帮助」与历史栏「提交操作」等按钮复用同一套 `gitnest_menu_popover` 表面与手型光标菜单项）
pub fn gn_dropdown_popover<T: gpui_kit::base::Selectable + IntoElement + 'static>(
    id: impl Into<ElementId>,
    width_px: f32,
    anchor: Anchor,
    trigger: T,
    p: GitNestPalette,
    content: impl Fn(
        WeakEntity<PopoverState>,
        GitNestPalette,
        &mut Window,
        &mut Context<PopoverState>,
    ) -> Div
    + 'static,
) -> Popover {
    gitnest_menu_popover(id, width_px, anchor, p)
        .trigger(trigger)
        .content(move |_, window, cx| {
            let pop = cx.entity().downgrade();
            let pal = GitNestPalette::from_cx(cx);
            content(pop, pal, window, cx)
        })
}
