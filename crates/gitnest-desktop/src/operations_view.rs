use std::time::Duration;

use chrono::{DateTime, Local, Utc};
use gitnest_core::{
    GitNestCommand, OperationState, RepositoryTarget, Workspace, WorkspaceOperation,
};
use gitnest_runtime::service_operations::{
    ResolvedOperationTarget, can_cancel_operation, can_retry_operation,
    canonicalize_operation_kind, legacy_operation_label, resolve_operation_targets,
    sanitize_operation_message,
};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{
    Sizable as _, StyledExt as _, scroll::ScrollableElement as _, tooltip::Tooltip,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{GitNestApp, OperationFilterTab};
use crate::icons::{
    icon_check, icon_close, icon_operations, icon_refresh, icon_repository, icon_warning,
};
use crate::theme::GitNestPalette;
use crate::ui_primitives::CONTROL_H_COMPACT;

#[derive(Default)]
pub struct OperationsUiState {
    pub feedback: Option<(bool, String, String)>,
    pub timer_active: bool,
    pub tick_count: u64,
    pub _tick_task: Option<Task<()>>,
}

impl OperationsUiState {
    pub fn new() -> Self {
        Self::default()
    }
}

pub fn operation_matches_filter(op: &WorkspaceOperation, filter: OperationFilterTab) -> bool {
    match filter {
        OperationFilterTab::All => true,
        OperationFilterTab::Active => matches!(
            op.state,
            OperationState::Queued | OperationState::Running | OperationState::Cancelling
        ),
        OperationFilterTab::Failed => {
            matches!(
                op.state,
                OperationState::Failed | OperationState::Interrupted
            )
        }
        OperationFilterTab::Completed => {
            matches!(
                op.state,
                OperationState::Succeeded | OperationState::Cancelled
            )
        }
    }
}

pub fn operation_state_label(state: OperationState) -> &'static str {
    match state {
        OperationState::Queued => "已排队",
        OperationState::Running => "进行中",
        OperationState::Cancelling => "取消中",
        OperationState::Succeeded => "已完成",
        OperationState::Failed => "失败",
        OperationState::Cancelled => "已取消",
        OperationState::Interrupted => "已中断",
    }
}

pub fn format_operation_phase(op: &WorkspaceOperation) -> Option<String> {
    if !matches!(
        op.state,
        OperationState::Running | OperationState::Cancelling
    ) {
        return None;
    }
    let kind = canonicalize_operation_kind(&op.kind);
    let measured = matches!(kind, "scan" | "status");
    if measured {
        Some(format!("{}%", op.progress.min(100)))
    } else if op.state == OperationState::Cancelling {
        Some("正在停止".into())
    } else if op.progress >= 75 {
        Some("正在更新状态".into())
    } else {
        Some("正在执行".into())
    }
}

pub fn format_operation_duration_secs(seconds: i64) -> String {
    let clamped = seconds.max(0);
    if clamped < 60 {
        format!("{clamped} 秒")
    } else {
        format!("{} 分 {} 秒", clamped / 60, clamped % 60)
    }
}

pub fn format_operation_time(op: &WorkspaceOperation, now_ms: i64) -> String {
    if op.state == OperationState::Queued {
        return "等待执行".into();
    }
    if matches!(
        op.state,
        OperationState::Running | OperationState::Cancelling
    ) {
        let Some(ref raw_start) = op.started_at else {
            return "尚未开始".into();
        };
        let Ok(dt) = DateTime::parse_from_rfc3339(raw_start) else {
            return "耗时未知".into();
        };
        let end_ms = op
            .finished_at
            .as_deref()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.timestamp_millis())
            .unwrap_or(now_ms);
        let secs = ((end_ms - dt.timestamp_millis()) as f64 / 1000.0).round() as i64;
        return format_operation_duration_secs(secs);
    }
    let Some(ts) = op.finished_at.as_deref().or(op.started_at.as_deref()) else {
        return "时间未知".into();
    };
    let Ok(parsed) = DateTime::parse_from_rfc3339(ts) else {
        return "时间未知".into();
    };
    let local_dt = parsed.with_timezone(&Local);
    local_dt.format("%Y/%m/%d %H:%M").to_string()
}

impl GitNestApp {
    /// M8-01：仅当存在活动任务时启动 1 秒刷新定时器，空闲时立即销毁定时器、零无谓重绘
    pub fn sync_operations_timer(&mut self, cx: &mut Context<Self>) {
        let has_active = self
            .runtime_snap
            .operations
            .iter()
            .any(|o| !o.background && o.state.is_active());
        if !has_active {
            if self.ops_ui.timer_active || self.ops_ui._tick_task.is_some() {
                self.ops_ui.timer_active = false;
                self.ops_ui._tick_task = None;
            }
            return;
        }
        if self.ops_ui.timer_active && self.ops_ui._tick_task.is_some() {
            return;
        }
        self.ops_ui.timer_active = true;
        let bg = cx.background_executor().clone();
        self.ops_ui._tick_task = Some(cx.spawn(async move |this, cx| {
            loop {
                bg.timer(Duration::from_secs(1)).await;
                let keep_going = this
                    .update(cx, |app, cx| {
                        let active = app
                            .runtime_snap
                            .operations
                            .iter()
                            .any(|o| !o.background && o.state.is_active());
                        if active {
                            app.ops_ui.tick_count = app.ops_ui.tick_count.wrapping_add(1);
                            cx.notify();
                            true
                        } else {
                            app.ops_ui.timer_active = false;
                            app.ops_ui._tick_task = None;
                            false
                        }
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    pub fn visible_operations(&self) -> Vec<WorkspaceOperation> {
        self.runtime_snap
            .operations
            .iter()
            .filter(|o| !o.background && operation_matches_filter(o, self.operations_filter))
            .cloned()
            .collect()
    }

    pub fn render_operations_page(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let p = GitNestPalette::from_cx(cx);
        let ws = &self.runtime_snap.workspace;
        let is_loading = !self.runtime_ready
            || (!self.workspace_restored
                && self.workspace_busy_op.is_some()
                && ws.repositories.is_empty());
        if is_loading {
            return render_operations_skeleton(p).into_any_element();
        }
        let has_configured_root = ws.path.is_some() || !ws.additional_roots.is_empty();
        if !has_configured_root {
            return render_unconfigured_operations_empty(p).into_any_element();
        }

        let all_ops: Vec<WorkspaceOperation> = self
            .runtime_snap
            .operations
            .iter()
            .filter(|o| !o.background)
            .cloned()
            .collect();

        let active_n = all_ops
            .iter()
            .filter(|o| {
                matches!(
                    o.state,
                    OperationState::Queued | OperationState::Running | OperationState::Cancelling
                )
            })
            .count();
        let succ_n = all_ops
            .iter()
            .filter(|o| o.state == OperationState::Succeeded)
            .count();
        let fail_n = all_ops
            .iter()
            .filter(|o| {
                matches!(
                    o.state,
                    OperationState::Failed | OperationState::Interrupted
                )
            })
            .count();
        let total_n = all_ops.len();

        let filter = self.operations_filter;
        let visible_ops: Vec<WorkspaceOperation> = all_ops
            .into_iter()
            .filter(|op| operation_matches_filter(op, filter))
            .collect();
        let now_ms = Utc::now().timestamp_millis();
        let cmd_busy = self.command_active_kind.is_some();

        div()
            .id("operations-center-scroll")
            .test_support()
            .flex()
            .flex_col()
            .size_full()
            .p_5()
            .pb_7()
            .gap_4()
            .bg(p.canvas)
            .overflow_y_scrollbar()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(20.))
                            .font_semibold()
                            .text_color(p.text)
                            .child("操作中心"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .line_height(px(18.))
                            .text_color(p.muted)
                            .child("Workspace 与单仓操作统一展示目标、阶段、进度、耗时和终态；取消不会伪造对已完成 Git 写入的回滚。"),
                    ),
            )
            .when_some(self.ops_ui.feedback.clone(), |el, (ok, title, msg)| {
                el.child(render_operations_toast(
                    ok,
                    title,
                    msg,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.ops_ui.feedback = None;
                        cx.notify();
                    }),
                ))
            })
            .child(
                div()
                    .id("operation-metric-grid")
                    .test_support()
                    .flex()
                    .items_stretch()
                    .gap_3()
                    .w_full()
                    .child(render_operation_metric(
                        "ops-metric-active",
                        "活动",
                        active_n,
                        "正在排队或执行的任务",
                        p.blue,
                        p.blue_soft,
                        icon_refresh(),
                        p,
                    ))
                    .child(render_operation_metric(
                        "ops-metric-completed",
                        "成功",
                        succ_n,
                        "最近完成的仓库操作",
                        p.green,
                        p.green_soft,
                        icon_check(),
                        p,
                    ))
                    .child(render_operation_metric(
                        "ops-metric-failed",
                        "失败",
                        fail_n,
                        "最近操作中的异常记录",
                        p.yellow,
                        p.yellow_soft,
                        icon_warning(),
                        p,
                    ))
                    .child(render_operation_metric(
                        "ops-metric-total",
                        "记录",
                        total_n,
                        "当前 Workspace 操作记录",
                        p.accent,
                        p.accent_soft,
                        icon_operations(),
                        p,
                    )),
            )
            .child(
                div()
                    .id("operation-history-panel")
                    .test_support()
                    .flex()
                    .flex_col()
                    .rounded(px(12.))
                    .bg(p.surface)
                    .border_1()
                    .border_color(p.border_soft)
                    .overflow_hidden()
                    .child(render_operations_panel_header(filter, p, cx))
                    .child(if visible_ops.is_empty() {
                        render_filtered_operations_empty(filter, p, cx).into_any_element()
                    } else {
                        div()
                            .id("operation-history-list")
                            .test_support()
                            .flex()
                            .flex_col()
                            .p_4()
                            .gap_2()
                            .children(visible_ops.into_iter().enumerate().map(|(ix, op)| {
                                render_operation_card(ix, op, ws, now_ms, cmd_busy, p, cx)
                            }))
                            .into_any_element()
                    }),
            )
            .into_any_element()
    }

    pub fn cancel_operation_from_ui(&mut self, op_id: &str, cx: &mut Context<Self>) {
        match self.runtime.cancel_operation_checked(op_id) {
            Ok(()) => {
                self.ops_ui.feedback = None;
                self.sync_from_runtime(cx);
            }
            Err(err) => {
                self.ops_ui.feedback = Some((false, "仓库操作未完成".into(), err.to_string()));
                cx.notify();
            }
        }
    }

    pub fn retry_failed_operation(
        &mut self,
        canonical_kind: &str,
        target: RepositoryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ops_ui.feedback = None;
        let prune = self.runtime_snap.settings.git.prune_on_fetch;
        let cmd = match canonical_kind {
            "fetch" => GitNestCommand::BatchFetch {
                targets: vec![target],
                remote: None,
                prune,
            },
            "pull" => GitNestCommand::BatchPullFfOnly {
                targets: vec![target],
            },
            _ => GitNestCommand::BatchPush {
                targets: vec![target],
                remote: None,
                force_with_lease: false,
            },
        };
        self.request_command_with_preflight(cmd, window, cx);
    }
}

fn render_operations_skeleton(p: GitNestPalette) -> impl IntoElement {
    div()
        .id("operations-loading-skeleton")
        .test_support()
        .aria_label("正在读取操作中心")
        .size_full()
        .p_5()
        .bg(p.canvas)
        .flex()
        .flex_col()
        .gap_4()
        .child(div().w(px(280.)).h(px(44.)).rounded(px(8.)).bg(p.surface_2))
        .child(div().flex().gap_3().w_full().children((0..4).map(|_| {
            div()
                .flex_1()
                .h(px(104.))
                .rounded(px(12.))
                .bg(p.surface)
                .border_1()
                .border_color(p.border_soft)
        })))
        .child(
            div()
                .w_full()
                .h(px(260.))
                .rounded(px(12.))
                .bg(p.surface)
                .border_1()
                .border_color(p.border_soft),
        )
}

fn render_unconfigured_operations_empty(p: GitNestPalette) -> impl IntoElement {
    div()
        .id("operations-unconfigured-view")
        .test_support()
        .size_full()
        .p_5()
        .bg(p.canvas)
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_size(px(20.))
                        .font_semibold()
                        .text_color(p.text)
                        .child("操作中心"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child("当前没有可展示的 Workspace 操作记录。"),
                ),
        )
        .child(
            div()
                .id("operations-empty-unconfigured")
                .test_support()
                .aria_label("暂无操作记录")
                .p_6()
                .rounded(px(12.))
                .bg(p.surface)
                .border_1()
                .border_color(p.border_soft)
                .flex()
                .items_start()
                .gap_3()
                .child(
                    div()
                        .w(px(36.))
                        .h(px(36.))
                        .rounded(px(10.))
                        .bg(p.surface_2)
                        .text_color(p.accent)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon_operations().small()),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .font_semibold()
                                .text_color(p.text)
                                .child("暂无操作记录"),
                        )
                        .child(
                            div().text_xs().text_color(p.muted).child(
                                "添加 Workspace 后，手动刷新、同步或 Git 操作会显示在这里。",
                            ),
                        ),
                ),
        )
}

fn render_operations_toast(
    ok: bool,
    title: String,
    message: String,
    p: GitNestPalette,
    on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let fg = if ok { p.green } else { p.red };
    let bg = if ok { p.green_soft } else { p.red_soft };
    div()
        .id("toast-ops-feedback")
        .test_support()
        .role(Role::Status)
        .w_full()
        .px_3p5()
        .py_2p5()
        .rounded(px(10.))
        .bg(p.surface)
        .border_1()
        .border_color(fg.opacity(0.35))
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2p5()
                .min_w_0()
                .child(
                    div()
                        .w(px(24.))
                        .h(px(24.))
                        .rounded(px(6.))
                        .bg(bg)
                        .text_color(fg)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(if ok {
                            icon_check().xsmall()
                        } else {
                            icon_warning().xsmall()
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_w_0()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(p.text)
                                .child(title),
                        )
                        .child(div().text_xs().text_color(p.text_soft).child(message)),
                ),
        )
        .child(
            div()
                .id("toast-ops-close")
                .test_support()
                .role(Role::Button)
                .aria_label("关闭操作提示")
                .w(px(24.))
                .h(px(24.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_color(p.muted)
                .hover(|s| s.bg(p.surface_hover).text_color(p.text))
                .flex()
                .items_center()
                .justify_center()
                .on_click(on_close)
                .child(icon_close().xsmall()),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_operation_metric(
    id: &'static str,
    label: &'static str,
    value: usize,
    description: &'static str,
    tone_fg: Hsla,
    tone_bg: Hsla,
    icon: gpui_kit::component::Icon,
    p: GitNestPalette,
) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .aria_label(format!("{label}: {value}"))
        .relative()
        .flex_1()
        .min_w_0()
        .min_h(px(104.))
        .p_4()
        .rounded(px(12.))
        .bg(p.surface)
        .border_1()
        .border_color(p.border_soft)
        .overflow_hidden()
        .flex()
        .flex_col()
        .child(
            div()
                .absolute()
                .left_0()
                .top(px(12.))
                .bottom(px(12.))
                .w(px(4.))
                .rounded_r(px(4.))
                .bg(tone_fg.opacity(0.74)),
        )
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(div().text_xs().truncate().text_color(p.muted).child(label))
                .child(
                    div()
                        .w(px(CONTROL_H_COMPACT))
                        .h(px(CONTROL_H_COMPACT))
                        .rounded(px(8.))
                        .bg(tone_bg)
                        .text_color(tone_fg)
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon.small()),
                ),
        )
        .child(
            div()
                .mt_2()
                .text_size(px(22.))
                .font_semibold()
                .text_color(p.text)
                .child(value.to_string()),
        )
        .child(
            div()
                .mt_1()
                .text_xs()
                .truncate()
                .text_color(p.muted)
                .child(description),
        )
}

fn render_operations_panel_header(
    filter: OperationFilterTab,
    p: GitNestPalette,
    cx: &mut Context<GitNestApp>,
) -> Div {
    let tabs = [
        (OperationFilterTab::All, "全部"),
        (OperationFilterTab::Active, "活动"),
        (OperationFilterTab::Failed, "失败"),
        (OperationFilterTab::Completed, "已完成"),
    ];
    div()
        .px_4()
        .py_3()
        .border_b_1()
        .border_color(p.border_soft)
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(div().text_color(p.accent).child(icon_operations().small()))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_semibold()
                        .text_color(p.text)
                        .child("操作记录"),
                )
                .child(div().text_xs().text_color(p.muted).child("最近任务优先")),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .children(tabs.into_iter().enumerate().map(|(ix, (tab, label))| {
                    let active = filter == tab;
                    div()
                        .id(("ops-filter", ix))
                        .test_support()
                        .role(Role::Button)
                        .aria_label(label)
                        .h(px(CONTROL_H_COMPACT))
                        .px_2p5()
                        .rounded(px(8.))
                        .cursor_pointer()
                        .bg(if active {
                            p.surface_hover
                        } else {
                            transparent_black()
                        })
                        .border_1()
                        .border_color(if active {
                            p.border_soft
                        } else {
                            transparent_black()
                        })
                        .text_xs()
                        .text_color(if active { p.text } else { p.muted })
                        .when(!active, |el| {
                            el.hover(|s| {
                                s.bg(p.surface_hover)
                                    .border_color(p.border_soft)
                                    .text_color(p.text)
                            })
                        })
                        .flex()
                        .items_center()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.operations_filter = tab;
                            cx.notify();
                        }))
                        .child(label)
                })),
        )
}

fn render_filtered_operations_empty(
    filter: OperationFilterTab,
    p: GitNestPalette,
    cx: &mut Context<GitNestApp>,
) -> impl IntoElement + use<> {
    div()
        .id("operations-filter-empty")
        .test_support()
        .p_6()
        .flex()
        .items_start()
        .gap_3()
        .child(
            div()
                .w(px(36.))
                .h(px(36.))
                .rounded(px(10.))
                .bg(p.surface_2)
                .text_color(p.green)
                .flex()
                .items_center()
                .justify_center()
                .child(icon_check().small()),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .items_start()
                .gap_1p5()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(p.text)
                        .child("当前筛选下没有操作"),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child("手动刷新、同步或 Git 操作后会显示在这里。"),
                )
                .when(filter != OperationFilterTab::All, |el| {
                    let hover_bg = p.hover_button_bg(p.surface_2);
                    el.child(
                        div()
                            .id("ops-reset-filter")
                            .test_support()
                            .role(Role::Button)
                            .aria_label("查看全部操作")
                            .mt_1()
                            .h(px(CONTROL_H_COMPACT))
                            .px_3()
                            .rounded(px(8.))
                            .cursor_pointer()
                            .bg(p.surface_2)
                            .border_1()
                            .border_color(p.border)
                            .text_xs()
                            .font_medium()
                            .text_color(p.text)
                            .hover(move |s| s.bg(hover_bg))
                            .flex()
                            .items_center()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.operations_filter = OperationFilterTab::All;
                                cx.notify();
                            }))
                            .child("查看全部操作"),
                    )
                }),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_operation_card(
    ix: usize,
    op: WorkspaceOperation,
    ws: &Workspace,
    now_ms: i64,
    cmd_busy: bool,
    p: GitNestPalette,
    cx: &mut Context<GitNestApp>,
) -> impl IntoElement + use<> {
    let canon_kind = canonicalize_operation_kind(&op.kind);
    let label = legacy_operation_label(&op);
    let state_txt = operation_state_label(op.state);
    let targets: Vec<ResolvedOperationTarget> = resolve_operation_targets(&op.target_ids, ws);
    let primary_target = (targets.len() == 1).then(|| targets[0].clone());
    let multi_target_count = targets.len();
    let unresolved_target_count = if targets.is_empty() {
        gitnest_runtime::service_operations::count_unresolved_non_placeholder_targets(
            &op.target_ids,
        )
    } else {
        0
    };

    let show_progress = matches!(
        op.state,
        OperationState::Running | OperationState::Cancelling
    );
    let measured_progress = matches!(canon_kind, "scan" | "status");
    let pct_ratio = (f32::from(op.progress.min(100)) / 100.0).clamp(0.0, 1.0);
    let phase_opt = format_operation_phase(&op);
    let time_str = format_operation_time(&op, now_ms);
    let msg_str = sanitize_operation_message(&op);
    let can_cancel = can_cancel_operation(&op);
    let can_retry = can_retry_operation(&op, targets.len());

    let (state_icon, icon_fg, icon_bg) = match op.state {
        OperationState::Failed | OperationState::Interrupted => {
            (icon_warning(), p.yellow, p.yellow_soft)
        }
        OperationState::Succeeded => (icon_check(), p.green, p.green_soft),
        OperationState::Cancelled => (icon_close(), p.muted, p.surface_3),
        OperationState::Queued | OperationState::Running | OperationState::Cancelling => {
            (icon_refresh(), p.blue, p.blue_soft)
        }
    };

    let op_id_cancel = op.id.clone();

    div()
        .id(("ops-card", ix))
        .test_support()
        .p_3()
        .gap_1p5()
        .rounded(px(8.))
        .bg(p.surface_2)
        .border_1()
        .border_color(p.border_soft)
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .w(px(20.))
                                .h(px(20.))
                                .rounded(px(6.))
                                .bg(icon_bg)
                                .text_color(icon_fg)
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(state_icon.xsmall()),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1()
                                .min_w_0()
                                .overflow_hidden()
                                .when_some(primary_target.clone(), |el, pt| {
                                    let t_jump = pt.target.clone();
                                    let full_path = pt.path.clone();
                                    let lbl = pt.label.clone();
                                    el.child(
                                        div()
                                            .id(("ops-primary-target", ix))
                                            .test_support()
                                            .role(Role::Button)
                                            .aria_label(lbl.clone())
                                            .cursor_pointer()
                                            .text_xs()
                                            .font_medium()
                                            .text_color(p.text_soft)
                                            .hover(|s| s.text_color(p.accent))
                                            .truncate()
                                            .tooltip(move |w, cx| {
                                                Tooltip::new(full_path.clone()).build(w, cx)
                                            })
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.activate_repository_target(
                                                    t_jump.clone(),
                                                    window,
                                                    cx,
                                                );
                                            }))
                                            .child(lbl),
                                    )
                                    .child(div().text_xs().text_color(p.muted).child("·"))
                                })
                                .child(
                                    div()
                                        .id(("ops-card-label", ix))
                                        .test_support()
                                        .aria_label(label)
                                        .text_xs()
                                        .font_medium()
                                        .text_color(p.text)
                                        .truncate()
                                        .child(label),
                                )
                                .when(primary_target.is_none() && multi_target_count > 1, |el| {
                                    el.child(
                                        div()
                                            .text_xs()
                                            .text_color(p.muted)
                                            .child(format!("· {multi_target_count} 个目标")),
                                    )
                                }),
                        ),
                )
                .child(
                    div()
                        .id(("ops-card-state", ix))
                        .test_support()
                        .aria_label(state_txt)
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(p.muted)
                        .child(state_txt),
                ),
        )
        .when(show_progress && measured_progress, |el| {
            el.child(
                div()
                    .id(("ops-progressbar", ix))
                    .test_support()
                    .role(Role::Meter)
                    .aria_label(format!("{label}进度"))
                    .w_full()
                    .h(px(4.))
                    .rounded(px(99.))
                    .bg(p.surface_3)
                    .overflow_hidden()
                    .child(
                        div()
                            .h_full()
                            .w(relative(pct_ratio))
                            .rounded(px(99.))
                            .bg(p.accent),
                    ),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .min_w_0()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(
                            div()
                                .id(("ops-card-msg", ix))
                                .test_support()
                                .aria_label(msg_str.clone())
                                .text_xs()
                                .text_color(p.muted)
                                .truncate()
                                .child(msg_str),
                        )
                        .when(multi_target_count > 1, |el| {
                            el.child(div().flex().items_center().flex_wrap().gap_1p5().children(
                                targets.into_iter().enumerate().map(|(t_ix, item)| {
                                    let sub_id = ix * 64 + t_ix;
                                    let t_jump = item.target;
                                    let t_path = item.path;
                                    let t_lbl = item.label;
                                    div()
                                        .id(("ops-multi-target", sub_id))
                                        .test_support()
                                        .role(Role::Button)
                                        .aria_label(t_lbl.clone())
                                        .cursor_pointer()
                                        .text_xs()
                                        .text_color(p.muted)
                                        .hover(|s| s.text_color(p.accent))
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .tooltip(move |w, cx| {
                                            Tooltip::new(t_path.clone()).build(w, cx)
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.activate_repository_target(
                                                t_jump.clone(),
                                                window,
                                                cx,
                                            );
                                        }))
                                        .child(icon_repository().xsmall())
                                        .child(div().truncate().max_w(px(180.)).child(t_lbl))
                                }),
                            ))
                        })
                        .when(unresolved_target_count > 0, |el| {
                            el.child(
                                div()
                                    .flex_shrink_0()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(format!("{unresolved_target_count} 个目标")),
                            )
                        }),
                )
                .child(render_operation_card_actions(
                    ix,
                    &op,
                    canon_kind,
                    primary_target,
                    phase_opt,
                    time_str,
                    can_retry,
                    can_cancel,
                    cmd_busy,
                    op_id_cancel,
                    p,
                    cx,
                )),
        )
}

#[allow(clippy::too_many_arguments)]
fn render_operation_card_actions(
    ix: usize,
    op: &WorkspaceOperation,
    canon_kind: &str,
    primary_target: Option<ResolvedOperationTarget>,
    phase_opt: Option<String>,
    time_str: String,
    can_retry: bool,
    can_cancel: bool,
    cmd_busy: bool,
    op_id_cancel: String,
    p: GitNestPalette,
    cx: &mut Context<GitNestApp>,
) -> impl IntoElement + use<> {
    let retry_kind = canon_kind.to_string();
    let is_cancelling = op.state == OperationState::Cancelling;
    div()
        .flex_shrink_0()
        .flex()
        .items_center()
        .gap_1p5()
        .when_some(phase_opt, |el, ph| {
            el.child(
                div()
                    .id(("ops-card-phase", ix))
                    .test_support()
                    .aria_label(ph.clone())
                    .text_xs()
                    .text_color(p.muted)
                    .child(ph),
            )
        })
        .child(div().text_xs().text_color(p.muted).child(time_str))
        .when(can_retry, |el| {
            if let Some(pt) = primary_target {
                let t_retry = pt.target;
                el.child(
                    div()
                        .id(("ops-retry", ix))
                        .test_support()
                        .role(Role::Button)
                        .aria_label("重新预检")
                        .h(px(24.))
                        .px_2()
                        .rounded(px(6.))
                        .bg(p.surface_3)
                        .border_1()
                        .border_color(p.border)
                        .text_xs()
                        .text_color(if cmd_busy {
                            p.text_disabled
                        } else {
                            p.text_soft
                        })
                        .when(cmd_busy, |b| b.opacity(0.6).cursor_not_allowed())
                        .when(!cmd_busy, |b| {
                            b.cursor_pointer()
                                .hover(|s| s.bg(p.surface_hover).text_color(p.text))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.retry_failed_operation(
                                        &retry_kind,
                                        t_retry.clone(),
                                        window,
                                        cx,
                                    );
                                }))
                        })
                        .flex()
                        .items_center()
                        .child("重新预检"),
                )
            } else {
                el
            }
        })
        .when(can_cancel, |el| {
            let btn_txt = if is_cancelling { "取消中" } else { "取消" };
            el.child(
                div()
                    .id(("ops-cancel", ix))
                    .test_support()
                    .role(Role::Button)
                    .aria_label(btn_txt)
                    .h(px(24.))
                    .px_2()
                    .rounded(px(6.))
                    .bg(p.red_soft)
                    .border_1()
                    .border_color(p.red.opacity(0.3))
                    .text_xs()
                    .text_color(p.red)
                    .when(is_cancelling, |b| b.opacity(0.65).cursor_not_allowed())
                    .when(!is_cancelling, |b| {
                        b.cursor_pointer()
                            .hover(|s| s.bg(p.red.opacity(0.22)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.cancel_operation_from_ui(&op_id_cancel, cx);
                            }))
                    })
                    .flex()
                    .items_center()
                    .child(btn_txt),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn filters_phases_and_durations_match_legacy_operation_center_tests() {
        let mut op = WorkspaceOperation {
            id: "op_1".into(),
            kind: "fetch".into(),
            scope: "repository".into(),
            background: false,
            target_ids: vec!["repo_a:wt_a".into()],
            state: OperationState::Running,
            progress: 10,
            succeeded: 0,
            failed: 0,
            message: "正在获取远程更新".into(),
            started_at: Some("2026-10-01T12:00:00Z".into()),
            finished_at: None,
            retry_command: None,
        };
        assert_eq!(format_operation_phase(&op).as_deref(), Some("正在执行"));
        op.progress = 80;
        assert_eq!(format_operation_phase(&op).as_deref(), Some("正在更新状态"));
        op.state = OperationState::Cancelling;
        assert_eq!(format_operation_phase(&op).as_deref(), Some("正在停止"));

        op.kind = "status".into();
        op.state = OperationState::Running;
        op.progress = 50;
        assert_eq!(format_operation_phase(&op).as_deref(), Some("50%"));

        assert_eq!(format_operation_duration_secs(0), "0 秒");
        assert_eq!(format_operation_duration_secs(42), "42 秒");
        assert_eq!(format_operation_duration_secs(125), "2 分 5 秒");

        op.state = OperationState::Cancelled;
        assert!(operation_matches_filter(&op, OperationFilterTab::Completed));
        op.state = OperationState::Interrupted;
        assert!(operation_matches_filter(&op, OperationFilterTab::Failed));
    }
}
