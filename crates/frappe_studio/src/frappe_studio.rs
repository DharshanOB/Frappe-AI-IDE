//! Native Frappe Studio workbench panel and full-width workspace dashboard for Benchpress.

mod dashboard;
#[cfg(test)]
mod frappe_studio_tests;
mod state;

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::Result;
use frappe_studio_core::{BenchInfo, BenchRunMode, BenchStatus, HealthItemStatus};
use gpui::{
    Action, App, AsyncWindowContext, Context, Entity, EntityId, EventEmitter, FocusHandle,
    Focusable, Global, IntoElement, ParentElement, Pixels, Render, Styled, Subscription, WeakEntity,
    Window, actions, px,
};
use settings::{DockSide, Settings as _};
use ui::{Button, ButtonSize, ButtonStyle, Icon, IconButton, IconName, Label, LabelSize, Tooltip, prelude::*};
use util::ResultExt as _;
use workspace::{
    Workspace,
    dock::{DockPosition, Panel, PanelEvent},
};

pub use dashboard::FrappeStudioDashboard;
pub use state::{FrappeStudioSettings, NoticeLevel, StudioStore};

actions!(
    frappe_studio,
    [
        /// Toggles focus on the Frappe Studio dock panel.
        ToggleFocus,
        /// Opens the full-width Frappe Studio dashboard tab in the active workspace pane.
        OpenDashboard,
        /// Refreshes local Frappe benches and environment health.
        Refresh,
    ]
);

const PANEL_KEY: &str = "FrappeStudioPanel";

#[derive(Default)]
struct StudioStoreRegistry {
    stores: HashMap<EntityId, WeakEntity<StudioStore>>,
}

impl Global for StudioStoreRegistry {}

fn get_or_create_store(workspace: &Workspace, cx: &mut App) -> Entity<StudioStore> {
    let workspace_id = workspace.project().entity_id();
    if let Some(registry) = cx.try_global::<StudioStoreRegistry>() {
        if let Some(existing) = registry
            .stores
            .get(&workspace_id)
            .and_then(WeakEntity::upgrade)
        {
            return existing;
        }
    }

    let project = workspace.project().clone();
    let store = cx.new(|cx| StudioStore::new(project, None, cx));
    let weak_store = store.downgrade();
    if !cx.has_global::<StudioStoreRegistry>() {
        cx.set_global(StudioStoreRegistry::default());
    }
    cx.update_global::<StudioStoreRegistry, _>(|registry, _| {
        registry.stores.retain(|_, weak| weak.upgrade().is_some());
        registry.stores.insert(workspace_id, weak_store);
    });
    store
}

pub fn init(cx: &mut App) {
    if !cx.has_global::<StudioStoreRegistry>() {
        cx.set_global(StudioStoreRegistry::default());
    }

    cx.on_app_quit(|cx| {
        let stores: Vec<Entity<StudioStore>> = cx
            .try_global::<StudioStoreRegistry>()
            .map(|registry| {
                registry
                    .stores
                    .values()
                    .filter_map(WeakEntity::upgrade)
                    .collect()
            })
            .unwrap_or_default();

        for store in stores {
            store.read(cx).stop_owned_benches_sync();
        }
        async {}
    })
    .detach();

    cx.observe_new(|workspace: &mut Workspace, _, _| {
        workspace.register_action(|workspace, _: &ToggleFocus, window, cx| {
            workspace.toggle_panel_focus::<FrappeStudioPanel>(window, cx);
        });
        workspace.register_action(|workspace, _: &OpenDashboard, window, cx| {
            let store = get_or_create_store(workspace, cx);
            open_dashboard(workspace, store, None, window, cx);
        });
    })
    .detach();
}

pub fn open_dashboard(
    workspace: &mut Workspace,
    store: Entity<StudioStore>,
    select_bench: Option<PathBuf>,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Entity<FrappeStudioDashboard> {
    if let Some(bench_path) = select_bench {
        store.update(cx, |store, cx| {
            store.select_bench(bench_path, cx);
        });
    }

    let existing = workspace
        .active_pane()
        .read(cx)
        .items()
        .find_map(|item| item.downcast::<FrappeStudioDashboard>());

    if let Some(existing) = existing {
        workspace.activate_item(&existing, true, true, window, cx);
        existing
    } else {
        let workspace_handle = workspace.weak_handle();
        let dashboard =
            cx.new(|cx| FrappeStudioDashboard::new(workspace_handle, store, window, cx));
        workspace.add_item_to_active_pane(
            Box::new(dashboard.clone()),
            None,
            true,
            window,
            cx,
        );
        dashboard
    }
}

pub struct FrappeStudioPanel {
    workspace: WeakEntity<Workspace>,
    store: Entity<StudioStore>,
    focus_handle: FocusHandle,
    is_active: bool,
    _subscriptions: Vec<Subscription>,
}

impl FrappeStudioPanel {
    pub async fn load(
        workspace: WeakEntity<Workspace>,
        mut cx: AsyncWindowContext,
    ) -> Result<Entity<Self>> {
        workspace.update_in(&mut cx, |workspace, window, cx| {
            let store = get_or_create_store(workspace, cx);
            let workspace_handle = cx.weak_entity();
            cx.new(|cx| Self::new(workspace_handle, store, window, cx))
        })
    }

    pub fn new(
        workspace: WeakEntity<Workspace>,
        store: Entity<StudioStore>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let store_subscription = cx.observe(&store, |_, _, cx| cx.notify());
        let release_store = store.downgrade();
        let release_subscription = cx.on_release(move |_, cx| {
            if let Some(store) = release_store.upgrade() {
                store.read(cx).stop_owned_benches_sync();
            }
        });
        Self {
            workspace,
            store,
            focus_handle: cx.focus_handle(),
            is_active: false,
            _subscriptions: vec![store_subscription, release_subscription],
        }
    }

    pub fn store(&self) -> &Entity<StudioStore> {
        &self.store
    }

    fn open_dashboard_for(&self, bench_path: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let store = self.store.clone();
        self.workspace
            .update(cx, |workspace, cx| {
                open_dashboard(workspace, store, bench_path, window, cx);
            })
            .log_err();
    }

    fn render_bench_row(&self, bench: &BenchInfo, cx: &mut Context<Self>) -> gpui::AnyElement {
        let bench_path = bench.realpath.clone();
        let bench_for_select = bench.realpath.clone();
        let bench_for_start = bench.realpath.clone();
        let bench_for_debug = bench.realpath.clone();
        let bench_for_stop = bench.realpath.clone();
        let bench_for_logs = bench.clone();
        let is_running = bench.status.is_running();
        let status_color = status_color(bench.status);
        let port_label = bench
            .ports
            .map(|ports| format!(":{}", ports.webserver_port))
            .unwrap_or_else(|| "no ports".to_string());

        v_flex()
            .id(SharedString::from(format!("studio-panel-bench-{}", bench.name)))
            .px_2()
            .py_1p5()
            .gap_1()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().colors().border_variant)
            .bg(cx.theme().colors().surface_background)
            .child(
                h_flex()
                    .justify_between()
                    .gap_1()
                    .child(
                        div()
                            .id(SharedString::from(format!("studio-open-{}", bench.name)))
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_dashboard_for(Some(bench_for_select.clone()), window, cx);
                            }))
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(Label::new(bench.name.clone()).weight(gpui::FontWeight::MEDIUM))
                                    .child(
                                        h_flex()
                                            .gap_1p5()
                                            .child(
                                                Label::new(bench.status.label())
                                                    .size(LabelSize::XSmall)
                                                    .color(status_color),
                                            )
                                            .child(
                                                Label::new(port_label)
                                                    .size(LabelSize::XSmall)
                                                    .color(Color::Muted),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_0p5()
                            .when(!is_running, |row| {
                                row.child(
                                    IconButton::new(
                                        SharedString::from(format!("panel-start-{}", bench.name)),
                                        IconName::PlayFilled,
                                    )
                                    .tooltip(Tooltip::text("Start Bench"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |store, cx| {
                                            store.start_bench(
                                                bench_for_start.clone(),
                                                BenchRunMode::Normal,
                                                cx,
                                            );
                                        });
                                    })),
                                )
                                .child(
                                    IconButton::new(
                                        SharedString::from(format!("panel-debug-{}", bench.name)),
                                        IconName::PlayOutlined,
                                    )
                                    .tooltip(Tooltip::text("Start in Debug Mode (without web)"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |store, cx| {
                                            store.start_bench(
                                                bench_for_debug.clone(),
                                                BenchRunMode::Debug,
                                                cx,
                                            );
                                        });
                                    })),
                                )
                            })
                            .when(is_running, |row| {
                                row.child(
                                    IconButton::new(
                                        SharedString::from(format!("panel-stop-{}", bench.name)),
                                        IconName::Stop,
                                    )
                                    .tooltip(Tooltip::text("Stop Bench"))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |store, cx| {
                                            store.stop_bench(bench_for_stop.clone(), cx);
                                        });
                                    })),
                                )
                            })
                            .child(
                                IconButton::new(
                                    SharedString::from(format!("panel-logs-{}", bench.name)),
                                    IconName::Terminal,
                                )
                                .tooltip(Tooltip::text("Open Bench Logs"))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let workspace = this.workspace.clone();
                                    this.store.update(cx, |store, cx| {
                                        store.open_bench_logs_terminal(
                                            &bench_for_logs,
                                            &workspace,
                                            window,
                                            cx,
                                        );
                                    });
                                })),
                            ),
                    ),
            )
            .when(bench.is_slow_wsl_mount, |card| {
                card.child(
                    Label::new("Slow /mnt/* WSL path")
                        .size(LabelSize::XSmall)
                        .color(Color::Warning),
                )
            })
            .when(!bench.port_conflicts.is_empty(), |card| {
                card.child(
                    Label::new(format!("{} port conflict(s)", bench.port_conflicts.len()))
                        .size(LabelSize::XSmall)
                        .color(Color::Warning),
                )
            })
            .when(bench_path.as_os_str().is_empty(), |card| card)
            .into_any_element()
    }
}

pub(crate) fn status_color(status: BenchStatus) -> Color {
    match status {
        BenchStatus::Running | BenchStatus::RunningOtherWindow => Color::Success,
        BenchStatus::Debug | BenchStatus::DebugOtherWindow => Color::Accent,
        BenchStatus::Degraded => Color::Warning,
        BenchStatus::Stopped => Color::Muted,
    }
}

impl EventEmitter<PanelEvent> for FrappeStudioPanel {}

impl Focusable for FrappeStudioPanel {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for FrappeStudioPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let benches = store.benches.clone();
        let is_loading = store.is_loading;
        let notice = store.notice.clone();
        let health_summary = store.health.as_ref().map(|report| {
            let missing = report
                .items
                .iter()
                .filter(|item| {
                    item.required
                        && matches!(
                            item.status,
                            HealthItemStatus::Missing | HealthItemStatus::Offline
                        )
                })
                .count();
            (report.environment.label(), missing)
        });

        v_flex()
            .id("frappe-studio-panel")
            .key_context("FrappeStudioPanel")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &Refresh, _, cx| {
                this.store.update(cx, |store, cx| store.refresh_all(cx));
            }))
            .size_full()
            .p_2()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .child(Icon::new(IconName::Server).size(ui::IconSize::Small))
                            .child(Label::new("Frappe Studio").weight(gpui::FontWeight::SEMIBOLD)),
                    )
                    .child(
                        IconButton::new("frappe-studio-panel-refresh", IconName::RotateCw)
                            .tooltip(Tooltip::text("Refresh Benches & Health"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.store.update(cx, |store, cx| store.refresh_all(cx));
                            })),
                    ),
            )
            .child(
                Button::new("frappe-studio-open-dashboard", "Open Dashboard")
                    .style(ButtonStyle::Filled)
                    .size(ButtonSize::Default)
                    .full_width()
                    .start_icon(Icon::new(IconName::ArrowUpRight).size(ui::IconSize::Small))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_dashboard_for(None, window, cx);
                    })),
            )
            .when_some(health_summary, |this, (env_label, missing)| {
                let (text, color) = if missing == 0 {
                    (format!("{env_label} · Environment ready"), Color::Success)
                } else {
                    (
                        format!("{env_label} · {missing} issue(s) need attention"),
                        Color::Warning,
                    )
                };
                this.child(
                    div()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .bg(cx.theme().colors().element_background)
                        .child(Label::new(text).size(LabelSize::XSmall).color(color)),
                )
            })
            .when_some(notice, |this, (message, level)| {
                let color = match level {
                    NoticeLevel::Success => Color::Success,
                    NoticeLevel::Warning => Color::Warning,
                    NoticeLevel::Error => Color::Error,
                    NoticeLevel::Info => Color::Muted,
                };
                this.child(
                    Label::new(message)
                        .size(LabelSize::XSmall)
                        .color(color),
                )
            })
            .child(
                div()
                    .id("frappe-studio-panel-benches")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(if is_loading && benches.is_empty() {
                        v_flex()
                            .p_2()
                            .child(Label::new("Discovering benches…").color(Color::Muted))
                    } else if benches.is_empty() {
                        v_flex()
                            .p_2()
                            .gap_1()
                            .child(Label::new("No local benches found.").color(Color::Muted))
                            .child(
                                Label::new("Open the dashboard to create or register a bench.")
                                    .size(LabelSize::XSmall)
                                    .color(Color::Muted),
                            )
                    } else {
                        let mut rows = Vec::with_capacity(benches.len());
                        for bench in &benches {
                            rows.push(self.render_bench_row(bench, cx));
                        }
                        v_flex().gap_1p5().children(rows)
                    }),
            )
    }
}

impl Panel for FrappeStudioPanel {
    fn persistent_name() -> &'static str {
        "Frappe Studio"
    }

    fn panel_key() -> &'static str {
        PANEL_KEY
    }

    fn position(&self, _window: &Window, cx: &App) -> DockPosition {
        match FrappeStudioSettings::get_global(cx).dock {
            DockSide::Left => DockPosition::Left,
            DockSide::Right => DockPosition::Right,
        }
    }

    fn position_is_valid(&self, position: DockPosition) -> bool {
        matches!(position, DockPosition::Left | DockPosition::Right)
    }

    fn set_position(&mut self, position: DockPosition, _: &mut Window, cx: &mut Context<Self>) {
        let fs = self.store.read(cx).fs().clone();
        settings::update_settings_file(fs, cx, move |settings, _| {
            let dock = match position {
                DockPosition::Left | DockPosition::Bottom => DockSide::Left,
                DockPosition::Right => DockSide::Right,
            };
            settings.frappe_studio.get_or_insert_default().dock = Some(dock);
        });
    }

    fn default_size(&self, _window: &Window, _cx: &App) -> Pixels {
        px(280.)
    }

    fn icon(&self, _window: &Window, _cx: &App) -> Option<IconName> {
        Some(IconName::Server)
    }

    fn icon_tooltip(&self, _window: &Window, _cx: &App) -> Option<&'static str> {
        Some("Frappe Studio")
    }

    fn toggle_action(&self) -> Box<dyn Action> {
        Box::new(ToggleFocus)
    }

    fn set_active(&mut self, active: bool, _window: &mut Window, cx: &mut Context<Self>) {
        self.is_active = active;
        if active {
            self.store.update(cx, |store, cx| {
                if store.benches.is_empty() || store.health.is_none() {
                    store.refresh_all(cx);
                }
            });
        }
    }

    fn activation_priority(&self) -> u32 {
        9
    }
}
