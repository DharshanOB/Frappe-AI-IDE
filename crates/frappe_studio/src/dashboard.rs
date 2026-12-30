use std::collections::HashSet;
use std::path::PathBuf;

use frappe_studio_core::{
    APP_PRESETS, AppInfo, BackupSiteInput, BenchInfo, BenchManager, BenchRunMode, BenchSource,
    CreateAppInput, CreateBenchInput, CreateSiteInput, DropSiteInput, GetAppInput,
    HealthItemStatus, HealthReport, MariadbAuthMode, RestoreSiteInput, SiteAppsStatus, SiteInfo,
    app_scaffolder::validate_app_name,
    bench_runner::validate_bench_name,
    pilot::{default_pilot_benches_dir, locate_pilot},
    site_manager::{site_browser_url, validate_site_name},
};
use gpui::{
    Anchor, App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, KeyDownEvent,
    MouseButton, ParentElement, PathPromptOptions, Render, SharedString, Styled, Subscription,
    WeakEntity, Window, px,
};
use settings::Settings as _;
use ui::{
    Banner, Button, ButtonSize, ButtonStyle, Checkbox, CommonAnimationExt, ContextMenu,
    ContextMenuEntry, CopyButton, Divider, Icon, IconButton, IconName, IconPosition, IconSize,
    Label, LabelSize, PopoverMenu, Severity, TintColor, ToggleState, Tooltip, prelude::*,
};
use ui_input::{ErasedEditorEvent, InputField};
use util::ResultExt as _;
use workspace::{Item, OpenOptions, Workspace};

use crate::{
    bench_status_icon, format_short_path, shorten_version,
    state::{ActivityEntry, ActivityStatus, FrappeStudioSettings, NoticeLevel, StudioStore},
    status_color,
};

const NODE_VERSION_PRESETS: &[&str] = &["24", "22", "20", "18"];
const FRAPPE_BRANCH_PRESETS: &[&str] = &["version-16", "version-15", "develop"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DashboardTab {
    #[default]
    Sites,
    Apps,
    Config,
    Activity,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DashboardDrawerTarget {
    NewBench,
    AddExistingBench,
    DbCredentials,
    NewSite,
    CreateApp,
    GetApp,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DashboardNavigation {
    pub bench_path: Option<PathBuf>,
    pub tab: Option<DashboardTab>,
    pub drawer: Option<DashboardDrawerTarget>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum UiDensity {
    #[default]
    Comfortable,
    Compact,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum ActiveDrawer {
    None,
    NewBench,
    AddExistingBench,
    DbCredentials,
    NewSite,
    RestoreSite { site_name: String },
    DropSite { site_name: String },
    CreateApp,
    GetApp,
}

struct FormInputs {
    bench_filter: Entity<InputField>,
    new_bench_name: Entity<InputField>,
    new_bench_parent: Entity<InputField>,
    new_bench_branch: Entity<InputField>,
    new_bench_python: Entity<InputField>,
    new_bench_node: Entity<InputField>,
    existing_bench_path: Entity<InputField>,
    db_username: Entity<InputField>,
    db_password: Entity<InputField>,
    site_name: Entity<InputField>,
    site_admin_password: Entity<InputField>,
    site_install_apps: Entity<InputField>,
    restore_db_path: Entity<InputField>,
    restore_public_files: Entity<InputField>,
    restore_private_files: Entity<InputField>,
    drop_confirm: Entity<InputField>,
    app_name: Entity<InputField>,
    app_title: Entity<InputField>,
    app_description: Entity<InputField>,
    app_publisher: Entity<InputField>,
    app_email: Entity<InputField>,
    app_license: Entity<InputField>,
    get_app_source: Entity<InputField>,
    get_app_branch: Entity<InputField>,
    node_override: Entity<InputField>,
}

impl FormInputs {
    fn new(window: &mut Window, cx: &mut Context<FrappeStudioDashboard>) -> Self {
        let default_benches_parent = std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join("frappe-benches"))
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|| "~/frappe-benches".to_string());

        let new_bench_parent =
            cx.new(|cx| InputField::new(window, cx, "Parent directory").label("Parent directory"));
        new_bench_parent.update(cx, |field, cx| {
            field.set_text(&default_benches_parent, window, cx);
        });
        let new_bench_branch =
            cx.new(|cx| InputField::new(window, cx, "version-16").label("Frappe branch"));
        new_bench_branch.update(cx, |field, cx| {
            field.set_text("version-16", window, cx);
        });
        let app_license = cx.new(|cx| InputField::new(window, cx, "MIT").label("License"));
        app_license.update(cx, |field, cx| {
            field.set_text("MIT", window, cx);
        });

        Self {
            bench_filter: cx.new(|cx| {
                InputField::new(window, cx, "Search benches… (/)")
                    .start_icon(IconName::MagnifyingGlass)
            }),
            new_bench_name: cx.new(|cx| {
                InputField::new(window, cx, "my-frappe-bench")
                    .label("Bench name")
                    .tab_index(1)
            }),
            new_bench_parent,
            new_bench_branch,
            new_bench_python: cx.new(|cx| {
                InputField::new(window, cx, "Auto (3.14 / 3.12)")
                    .label("Python version")
                    .tab_index(3)
            }),
            new_bench_node: cx.new(|cx| {
                InputField::new(window, cx, "Auto (24 / 20)")
                    .label("Node.js version")
                    .tab_index(4)
            }),
            existing_bench_path: cx.new(|cx| {
                InputField::new(window, cx, "/home/user/frappe-bench")
                    .label("Bench directory")
                    .tab_index(1)
            }),
            db_username: cx.new(|cx| {
                InputField::new(window, cx, "root")
                    .label("Root username")
                    .tab_index(1)
            }),
            db_password: cx.new(|cx| {
                InputField::new(window, cx, "MariaDB root password")
                    .label("Root password")
                    .masked(true)
                    .tab_index(2)
            }),
            site_name: cx.new(|cx| {
                InputField::new(window, cx, "demo.localhost")
                    .label("Site name")
                    .tab_index(1)
            }),
            site_admin_password: cx.new(|cx| {
                InputField::new(window, cx, "Administrator password")
                    .label("Administrator password")
                    .masked(true)
                    .tab_index(2)
            }),
            site_install_apps: cx.new(|cx| {
                InputField::new(window, cx, "Optional extra apps, comma-separated")
                    .label("Additional apps (optional)")
                    .tab_index(3)
            }),
            restore_db_path: cx.new(|cx| {
                InputField::new(window, cx, "/path/to/database.sql.gz")
                    .label("Database backup (.sql / .sql.gz)")
                    .tab_index(1)
            }),
            restore_public_files: cx.new(|cx| {
                InputField::new(window, cx, "Optional public files .tar")
                    .label("Public files archive (optional)")
                    .tab_index(2)
            }),
            restore_private_files: cx.new(|cx| {
                InputField::new(window, cx, "Optional private files .tar")
                    .label("Private files archive (optional)")
                    .tab_index(3)
            }),
            drop_confirm: cx.new(|cx| {
                InputField::new(window, cx, "Type the exact site name to confirm")
                    .label("Confirmation")
                    .tab_index(1)
            }),
            app_name: cx.new(|cx| {
                InputField::new(window, cx, "my_custom_app")
                    .label("App name (snake_case)")
                    .tab_index(1)
            }),
            app_title: cx.new(|cx| {
                InputField::new(window, cx, "My Custom App")
                    .label("App title")
                    .tab_index(2)
            }),
            app_description: cx.new(|cx| {
                InputField::new(window, cx, "Short description")
                    .label("Description")
                    .tab_index(3)
            }),
            app_publisher: cx.new(|cx| {
                InputField::new(window, cx, "Publisher name")
                    .label("Publisher")
                    .tab_index(4)
            }),
            app_email: cx.new(|cx| {
                InputField::new(window, cx, "dev@example.com")
                    .label("Publisher email")
                    .tab_index(5)
            }),
            app_license,
            get_app_source: cx.new(|cx| {
                InputField::new(
                    window,
                    cx,
                    "Git URL or app name (e.g. https://github.com/frappe/erpnext)",
                )
                .label("Repository URL or app name")
                .tab_index(1)
            }),
            get_app_branch: cx.new(|cx| {
                InputField::new(window, cx, "Optional branch (e.g. version-16)")
                    .label("Branch (optional)")
                    .tab_index(2)
            }),
            node_override: cx.new(|cx| {
                InputField::new(window, cx, "Custom fnm version (e.g. 20 or 24)")
            }),
        }
    }
}

pub struct FrappeStudioDashboard {
    workspace: WeakEntity<Workspace>,
    store: Entity<StudioStore>,
    focus_handle: FocusHandle,
    active_tab: DashboardTab,
    active_drawer: ActiveDrawer,
    density: UiDensity,
    rail_collapsed: bool,
    show_health_details: bool,
    activity_only_current_bench: bool,
    collapsed_operations: HashSet<String>,
    new_bench_manager: BenchManager,
    new_bench_database: &'static str,
    new_bench_skip_assets: bool,
    new_site_selected_apps: HashSet<String>,
    create_app_target_site: Option<String>,
    drop_backup_before_drop: bool,
    create_app_git_repo: bool,
    create_app_github_workflow: bool,
    inputs: FormInputs,
    _subscriptions: Vec<Subscription>,
}

impl FrappeStudioDashboard {
    pub fn new(
        workspace: WeakEntity<Workspace>,
        store: Entity<StudioStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut subscriptions = vec![cx.observe(&store, |_, _, cx| cx.notify())];
        store.update(cx, |store, cx| {
            if store.benches.is_empty() || store.health.is_none() {
                store.refresh_all(cx);
            } else if let Some(selected) = store.selected_bench_path.clone() {
                store.ensure_site_apps_loaded(&selected, cx);
            }
        });
        let inputs = FormInputs::new(window, cx);

        let reactive_fields = [
            inputs.bench_filter.clone(),
            inputs.drop_confirm.clone(),
            inputs.new_bench_name.clone(),
            inputs.new_bench_parent.clone(),
            inputs.existing_bench_path.clone(),
            inputs.db_password.clone(),
            inputs.site_name.clone(),
            inputs.site_admin_password.clone(),
            inputs.restore_db_path.clone(),
            inputs.app_name.clone(),
            inputs.get_app_source.clone(),
        ];
        for field in reactive_fields {
            let view = cx.weak_entity();
            let field_weak = field.downgrade();
            let editor = field.read(cx).editor().clone();
            subscriptions.push(editor.subscribe(
                Box::new(move |event, _window, cx| {
                    if event == ErasedEditorEvent::BufferEdited {
                        field_weak
                            .update(cx, |input, cx| {
                                input.set_error(None::<&str>, cx);
                            })
                            .log_err();
                        view.update(cx, |_, cx| cx.notify()).log_err();
                    }
                }),
                window,
                cx,
            ));
        }

        let default_manager = if locate_pilot().is_some() {
            BenchManager::Pilot
        } else {
            BenchManager::Bench
        };

        Self {
            workspace,
            store,
            focus_handle: cx.focus_handle(),
            active_tab: DashboardTab::Sites,
            active_drawer: ActiveDrawer::None,
            density: UiDensity::Comfortable,
            rail_collapsed: false,
            show_health_details: false,
            activity_only_current_bench: false,
            collapsed_operations: HashSet::new(),
            new_bench_manager: default_manager,
            new_bench_database: "mariadb",
            new_bench_skip_assets: false,
            new_site_selected_apps: HashSet::new(),
            create_app_target_site: None,
            drop_backup_before_drop: true,
            create_app_git_repo: true,
            create_app_github_workflow: false,
            inputs,
            _subscriptions: subscriptions,
        }
    }

    pub fn active_tab(&self) -> DashboardTab {
        self.active_tab
    }

    pub fn set_active_tab(&mut self, tab: DashboardTab, cx: &mut Context<Self>) {
        self.active_tab = tab;
        cx.notify();
    }

    pub fn apply_navigation(
        &mut self,
        navigation: DashboardNavigation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = navigation.tab {
            self.active_tab = tab;
        }
        if let Some(drawer) = navigation.drawer {
            let target = match drawer {
                DashboardDrawerTarget::NewBench => ActiveDrawer::NewBench,
                DashboardDrawerTarget::AddExistingBench => ActiveDrawer::AddExistingBench,
                DashboardDrawerTarget::DbCredentials => ActiveDrawer::DbCredentials,
                DashboardDrawerTarget::NewSite => ActiveDrawer::NewSite,
                DashboardDrawerTarget::CreateApp => ActiveDrawer::CreateApp,
                DashboardDrawerTarget::GetApp => ActiveDrawer::GetApp,
            };
            self.open_drawer(target, window, cx);
        } else {
            cx.notify();
        }
    }

    fn clear_form_errors(&self, cx: &mut Context<Self>) {
        for field in [
            &self.inputs.new_bench_name,
            &self.inputs.new_bench_parent,
            &self.inputs.existing_bench_path,
            &self.inputs.db_password,
            &self.inputs.site_name,
            &self.inputs.site_admin_password,
            &self.inputs.restore_db_path,
            &self.inputs.drop_confirm,
            &self.inputs.app_name,
            &self.inputs.get_app_source,
        ] {
            field.update(cx, |input, cx| input.set_error(None::<&str>, cx));
        }
    }

    fn open_drawer(&mut self, drawer: ActiveDrawer, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_form_errors(cx);
        let focus_target: Option<Entity<InputField>> = match &drawer {
            ActiveDrawer::None => None,
            ActiveDrawer::NewBench => Some(self.inputs.new_bench_name.clone()),
            ActiveDrawer::AddExistingBench => Some(self.inputs.existing_bench_path.clone()),
            ActiveDrawer::DbCredentials => Some(self.inputs.db_password.clone()),
            ActiveDrawer::NewSite => {
                self.new_site_selected_apps.clear();
                Some(self.inputs.site_name.clone())
            }
            ActiveDrawer::RestoreSite { .. } => Some(self.inputs.restore_db_path.clone()),
            ActiveDrawer::DropSite { .. } => {
                self.drop_backup_before_drop = true;
                self.inputs.drop_confirm.update(cx, |field, cx| {
                    field.clear(window, cx);
                });
                Some(self.inputs.drop_confirm.clone())
            }
            ActiveDrawer::CreateApp => {
                self.create_app_target_site = None;
                Some(self.inputs.app_name.clone())
            }
            ActiveDrawer::GetApp => Some(self.inputs.get_app_source.clone()),
        };
        self.active_drawer = drawer;
        if let Some(target) = focus_target {
            let handle = target.read(cx).focus_handle(cx);
            window.focus(&handle, cx);
        }
        cx.notify();
    }

    fn close_drawer(&mut self, cx: &mut Context<Self>) {
        self.active_drawer = ActiveDrawer::None;
        cx.notify();
    }

    fn pick_path_into_input(
        &self,
        input: Entity<InputField>,
        files: bool,
        directories: bool,
        prompt: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files,
            directories,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn_in(window, async move |_, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                if let Some(chosen) = paths.into_iter().next() {
                    let chosen_text = chosen.to_string_lossy().into_owned();
                    cx.update(|window, cx| {
                        input.update(cx, |field, cx| {
                            field.set_text(&chosen_text, window, cx);
                        });
                    })
                    .log_err();
                }
            }
        })
        .detach();
    }

    fn pick_and_add_existing_bench(&self, window: &mut Window, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Select existing Frappe bench directory".into()),
        });
        let store = self.store.clone();
        cx.spawn_in(window, async move |_, cx| {
            if let Ok(Ok(Some(paths))) = receiver.await {
                if let Some(chosen) = paths.into_iter().next() {
                    let chosen_text = chosen.to_string_lossy().into_owned();
                    cx.update(|_, cx| {
                        store.update(cx, |store, cx| {
                            store.add_manual_bench(chosen_text, cx);
                        });
                    })
                    .log_err();
                }
            }
        })
        .detach();
    }

    fn render_path_picker_row(
        &self,
        button_id: &'static str,
        input: Entity<InputField>,
        files: bool,
        directories: bool,
        prompt: &'static str,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let input_for_picker = input.clone();
        h_flex()
            .w_full()
            .min_w_0()
            .items_end()
            .gap_2()
            .child(div().flex_1().min_w_0().child(input))
            .child(
                div().flex_shrink_0().pb(px(2.)).child(
                    Button::new(button_id, "Browse…")
                        .style(ButtonStyle::Subtle)
                        .start_icon(Icon::new(IconName::FolderOpen).size(IconSize::Small))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.pick_path_into_input(
                                input_for_picker.clone(),
                                files,
                                directories,
                                prompt,
                                window,
                                cx,
                            );
                        })),
                ),
            )
            .into_any_element()
    }

    fn render_left_rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let filter_text = self
            .inputs
            .bench_filter
            .read(cx)
            .text(cx)
            .trim()
            .to_ascii_lowercase();
        let selected_path = store.selected_bench_path.clone();
        let benches: Vec<BenchInfo> = store
            .benches
            .iter()
            .filter(|bench| {
                filter_text.is_empty()
                    || bench.name.to_ascii_lowercase().contains(&filter_text)
                    || bench
                        .path
                        .to_string_lossy()
                        .to_ascii_lowercase()
                        .contains(&filter_text)
            })
            .cloned()
            .collect();
        let health = store.health.clone();
        let is_loading = store.is_loading;
        let is_refreshing_health = store.is_refreshing_health;
        let is_busy = store.is_busy;
        let db_auth_summary = store.db_auth_summary(cx);
        let mcp_attached = store.is_mcp_server_registered(cx);
        let (db_badge_text, db_badge_color) = if db_auth_summary.starts_with("socket") {
            ("socket", Color::Muted)
        } else if db_auth_summary.contains("saved") {
            ("saved", Color::Success)
        } else {
            ("not set", Color::Muted)
        };
        let db_icon_color = if db_badge_color == Color::Success {
            Color::Success
        } else {
            Color::Muted
        };
        let is_compact = self.density == UiDensity::Compact;
        let has_filter = !filter_text.is_empty();

        if self.rail_collapsed {
            return v_flex()
                .w(px(44.))
                .flex_shrink_0()
                .h_full()
                .overflow_hidden()
                .items_center()
                .border_r_1()
                .border_color(cx.theme().colors().border)
                .bg(cx.theme().colors().panel_background)
                .py_2p5()
                .gap_2()
                .child(
                    IconButton::new("expand-dashboard-rail", IconName::ThreadsSidebarLeftOpen)
                        .icon_size(IconSize::Small)
                        .tooltip(Tooltip::text("Show bench list"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.rail_collapsed = false;
                            cx.notify();
                        })),
                )
                .child(
                    IconButton::new("collapsed-new-bench", IconName::Plus)
                        .icon_size(IconSize::Small)
                        .tooltip(Tooltip::text("Create New Bench"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_drawer(ActiveDrawer::NewBench, window, cx);
                        })),
                )
                .child(
                    IconButton::new("collapsed-refresh", IconName::RotateCw)
                        .icon_size(IconSize::Small)
                        .disabled(is_refreshing_health || is_loading)
                        .tooltip(Tooltip::text("Refresh benches and environment (Ctrl/Cmd+R)"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.store.update(cx, |store, cx| store.refresh_all(cx));
                        })),
                )
                .when(is_busy, |rail| {
                    rail.child(
                        div().mt_auto().child(
                            Icon::new(IconName::LoadCircle)
                                .size(IconSize::Small)
                                .color(Color::Accent)
                                .with_rotate_animation(2),
                        ),
                    )
                });
        }

        v_flex()
            .w(px(276.))
            .flex_shrink_0()
            .h_full()
            .overflow_hidden()
            .border_r_1()
            .border_color(cx.theme().colors().border)
            .bg(cx.theme().colors().panel_background)
            .p_3()
            .gap_2()
            .child(self.render_health_bar(health.as_ref(), is_refreshing_health || is_loading, cx))
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .gap_1()
                    .child(div().flex_1().min_w_0().child(self.inputs.bench_filter.clone()))
                    .when(has_filter, |row| {
                        row.child(
                            div().flex_shrink_0().child(
                                IconButton::new("clear-bench-filter", IconName::Close)
                                    .icon_size(IconSize::XSmall)
                                    .tooltip(Tooltip::text("Clear search"))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.inputs.bench_filter.update(cx, |field, cx| {
                                            field.clear(window, cx);
                                        });
                                        cx.notify();
                                    })),
                            ),
                        )
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .px_0p5()
                    .child(
                        Label::new(format!("BENCHES ({})", benches.len()))
                            .size(LabelSize::XSmall)
                            .weight(gpui::FontWeight::SEMIBOLD)
                            .color(Color::Muted),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_0p5()
                            .child(
                                Button::new(
                                    "toggle-rail-density",
                                    if is_compact { "Compact" } else { "Comfortable" },
                                )
                                .style(ButtonStyle::Subtle)
                                .size(ButtonSize::Compact)
                                .tooltip(Tooltip::text(
                                    "Toggle list density (Comfortable / Compact)",
                                ))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.density = if this.density == UiDensity::Compact {
                                        UiDensity::Comfortable
                                    } else {
                                        UiDensity::Compact
                                    };
                                    cx.notify();
                                })),
                            )
                            .child(
                                IconButton::new(
                                    "collapse-dashboard-rail",
                                    IconName::ThreadsSidebarLeftClosed,
                                )
                                .icon_size(IconSize::XSmall)
                                .tooltip(Tooltip::text("Collapse bench list"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.rail_collapsed = true;
                                    cx.notify();
                                })),
                            ),
                    ),
            )
            .child(
                div()
                    .id("dashboard-bench-list")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .overflow_x_hidden()
                    .child(if is_loading && benches.is_empty() {
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .p_2()
                            .child(Label::new("Discovering benches…").color(Color::Muted))
                    } else if benches.is_empty() {
                        v_flex().w_full().min_w_0().p_2().child(
                            Label::new("No matching benches.")
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        )
                    } else {
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_1()
                            .children(benches.iter().map(|bench| {
                                let is_selected = selected_path.as_ref().is_some_and(|selected| {
                                    selected == &bench.realpath || selected == &bench.path
                                });
                                let bench_path = bench.realpath.clone();
                                let port_text = bench
                                    .ports
                                    .map(|ports| format!(":{}", ports.webserver_port))
                                    .unwrap_or_else(|| "no ports".to_string());
                                let compact = self.density == UiDensity::Compact;

                                h_flex()
                                    .id(SharedString::from(format!("rail-bench-{}", bench.name)))
                                    .w_full()
                                    .min_w_0()
                                    .justify_between()
                                    .gap_1p5()
                                    .px_2()
                                    .py(if compact { px(5.) } else { px(8.) })
                                    .rounded_md()
                                    .border_1()
                                    .border_color(if is_selected {
                                        cx.theme().colors().border_focused
                                    } else {
                                        cx.theme().colors().border_variant
                                    })
                                    .bg(if is_selected {
                                        cx.theme().colors().element_selected
                                    } else {
                                        cx.theme().colors().surface_background
                                    })
                                    .cursor_pointer()
                                    .hover(|style| style.bg(cx.theme().colors().element_hover))
                                    .tooltip(Tooltip::text(bench.path.display().to_string()))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |store, cx| {
                                            store.select_bench(bench_path.clone(), cx);
                                        });
                                    }))
                                    .child(
                                        h_flex()
                                            .flex_1()
                                            .min_w_0()
                                            .overflow_hidden()
                                            .gap_1p5()
                                            .child(
                                                div().flex_shrink_0().child(
                                                    Icon::new(bench_status_icon(bench.status))
                                                        .size(IconSize::XSmall)
                                                        .color(status_color(bench.status)),
                                                ),
                                            )
                                            .child(
                                                v_flex()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .overflow_hidden()
                                                    .child(
                                                        Label::new(bench.name.clone())
                                                            .size(LabelSize::Small)
                                                            .weight(gpui::FontWeight::MEDIUM)
                                                            .truncate(),
                                                    )
                                                    .when(!compact, |col| {
                                                        col.child(
                                                            Label::new(format!(
                                                                "{} · {} · {} site(s) · {} app(s)",
                                                                bench.manager.label(),
                                                                bench.status.label(),
                                                                bench.sites.len(),
                                                                bench.apps.len()
                                                            ))
                                                            .size(LabelSize::XSmall)
                                                            .color(Color::Muted)
                                                            .truncate(),
                                                        )
                                                    }),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .flex_shrink_0()
                                            .gap_1()
                                            .when(
                                                bench.is_slow_wsl_mount
                                                    || !bench.port_conflicts.is_empty(),
                                                |meta| {
                                                    meta.child(
                                                        Icon::new(IconName::Warning)
                                                            .size(IconSize::XSmall)
                                                            .color(Color::Warning),
                                                    )
                                                },
                                            )
                                            .child(mono_pill(port_text, Color::Muted, cx)),
                                    )
                            }))
                    }),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .pt_2p5()
                    .border_t_1()
                    .border_color(cx.theme().colors().border_variant)
                    .child(
                        h_flex()
                            .id("rail-new-bench")
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .py_1p5()
                            .rounded_md()
                            .border_1()
                            .border_color(cx.theme().colors().border)
                            .bg(cx.theme().colors().element_background)
                            .cursor_pointer()
                            .hover(|style| style.bg(cx.theme().colors().element_hover))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_drawer(ActiveDrawer::NewBench, window, cx);
                            }))
                            .child(
                                h_flex()
                                    .w(px(16.))
                                    .flex_shrink_0()
                                    .justify_center()
                                    .child(
                                        Icon::new(IconName::Plus)
                                            .size(IconSize::Small)
                                            .color(Color::Accent),
                                    ),
                            )
                            .child(
                                div().flex_1().min_w_0().overflow_hidden().child(
                                    Label::new("New Bench")
                                        .size(LabelSize::Small)
                                        .weight(gpui::FontWeight::MEDIUM)
                                        .truncate(),
                                ),
                            ),
                    )
                    .child(
                        h_flex()
                            .id("rail-add-existing")
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(gpui::transparent_black())
                            .cursor_pointer()
                            .hover(|style| style.bg(cx.theme().colors().element_hover))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.pick_and_add_existing_bench(window, cx);
                            }))
                            .child(
                                h_flex()
                                    .w(px(16.))
                                    .flex_shrink_0()
                                    .justify_center()
                                    .child(
                                        Icon::new(IconName::Folder)
                                            .size(IconSize::XSmall)
                                            .color(Color::Muted),
                                    ),
                            )
                            .child(
                                div().flex_1().min_w_0().overflow_hidden().child(
                                    Label::new("Add Existing Bench…")
                                        .size(LabelSize::Small)
                                        .truncate(),
                                ),
                            ),
                    )
                    .child(
                        h_flex()
                            .id("rail-db-credentials")
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(gpui::transparent_black())
                            .cursor_pointer()
                            .hover(|style| style.bg(cx.theme().colors().element_hover))
                            .tooltip(Tooltip::text(format!("MariaDB auth: {db_auth_summary}")))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_drawer(ActiveDrawer::DbCredentials, window, cx);
                            }))
                            .child(
                                h_flex()
                                    .w(px(16.))
                                    .flex_shrink_0()
                                    .justify_center()
                                    .child(
                                        Icon::new(IconName::Lock)
                                            .size(IconSize::XSmall)
                                            .color(db_icon_color),
                                    ),
                            )
                            .child(
                                div().flex_1().min_w_0().overflow_hidden().child(
                                    Label::new("DB Credentials")
                                        .size(LabelSize::Small)
                                        .truncate(),
                                ),
                            )
                            .child(pill(db_badge_text, db_badge_color, cx)),
                    )
                    .child(
                        h_flex()
                            .id("rail-attach-mcp")
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .gap_2()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .border_1()
                            .border_color(gpui::transparent_black())
                            .cursor_pointer()
                            .hover(|style| style.bg(cx.theme().colors().element_hover))
                            .tooltip(Tooltip::text(
                                "Register `frappe-studio-mcp` in Benchpress context_servers for Antigravity and Claude",
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.store.update(cx, |store, cx| {
                                    store.register_mcp_server(cx);
                                });
                            }))
                            .child(
                                h_flex()
                                    .w(px(16.))
                                    .flex_shrink_0()
                                    .justify_center()
                                    .child(
                                        Icon::new(IconName::Link)
                                            .size(IconSize::XSmall)
                                            .color(if mcp_attached {
                                                Color::Success
                                            } else {
                                                Color::Muted
                                            }),
                                    ),
                            )
                            .child(
                                div().flex_1().min_w_0().overflow_hidden().child(
                                    Label::new(if mcp_attached {
                                        "MCP Server"
                                    } else {
                                        "Attach MCP Server"
                                    })
                                    .size(LabelSize::Small)
                                    .truncate(),
                                ),
                            )
                            .when(mcp_attached, |row| {
                                row.child(pill("attached", Color::Success, cx))
                            }),
                    )
                    .when(is_busy, |footer| {
                        footer.child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .items_center()
                                .gap_1p5()
                                .px_2()
                                .py_1()
                                .child(
                                    Icon::new(IconName::LoadCircle)
                                        .size(IconSize::XSmall)
                                        .color(Color::Accent)
                                        .with_rotate_animation(2),
                                )
                                .child(
                                    Label::new("Operation in progress…")
                                        .size(LabelSize::XSmall)
                                        .color(Color::Muted)
                                        .truncate(),
                                ),
                        )
                    }),
            )
    }

    fn render_health_bar(
        &self,
        health: Option<&HealthReport>,
        is_refreshing: bool,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let env_label = health
            .map(|report| report.environment.label())
            .unwrap_or("Environment");
        let (summary_icon, summary_color, summary_text) = match health {
            None => (IconName::RotateCw, Color::Muted, "Checking…".to_string()),
            Some(report) => {
                let req_issues: Vec<_> = report
                    .items
                    .iter()
                    .filter(|item| item.required && item.status != HealthItemStatus::Ok)
                    .collect();
                let opt_issues = report
                    .items
                    .iter()
                    .filter(|item| !item.required && item.status != HealthItemStatus::Ok)
                    .count();
                if !req_issues.is_empty() {
                    if req_issues.len() == 1
                        && req_issues[0].id == "mariadb"
                        && req_issues[0].status == HealthItemStatus::Offline
                    {
                        (IconName::XCircle, Color::Error, "MariaDB offline".to_string())
                    } else {
                        (
                            IconName::XCircle,
                            Color::Error,
                            format!(
                                "{} required issue{}",
                                req_issues.len(),
                                if req_issues.len() == 1 { "" } else { "s" }
                            ),
                        )
                    }
                } else if opt_issues > 0 {
                    (
                        IconName::Warning,
                        Color::Warning,
                        format!("{opt_issues} optional missing"),
                    )
                } else {
                    (IconName::Check, Color::Success, "Healthy".to_string())
                }
            }
        };

        v_flex()
            .w_full()
            .min_w_0()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().colors().border_variant)
            .bg(cx.theme().colors().surface_background)
            .p_2()
            .gap_1p5()
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .child(
                        h_flex()
                            .id("health-bar-trigger")
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .items_center()
                            .gap_1p5()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_health_details = !this.show_health_details;
                                cx.notify();
                            }))
                            .child(
                                div().flex_shrink_0().child(
                                    Icon::new(summary_icon)
                                        .size(IconSize::XSmall)
                                        .color(summary_color),
                                ),
                            )
                            .child(
                                Label::new(env_label)
                                    .size(LabelSize::XSmall)
                                    .weight(gpui::FontWeight::SEMIBOLD)
                                    .flex_none(),
                            )
                            .child(
                                Label::new(summary_text)
                                    .size(LabelSize::XSmall)
                                    .color(summary_color)
                                    .truncate(),
                            )
                            .child(
                                div().flex_shrink_0().child(
                                    Icon::new(if self.show_health_details {
                                        IconName::ChevronDown
                                    } else {
                                        IconName::ChevronRight
                                    })
                                    .size(IconSize::XSmall)
                                    .color(Color::Muted),
                                ),
                            ),
                    )
                    .child(
                        div().flex_shrink_0().child(
                            IconButton::new("rail-health-refresh", IconName::RotateCw)
                                .icon_size(IconSize::XSmall)
                                .disabled(is_refreshing)
                                .tooltip(Tooltip::text("Refresh benches and environment (Ctrl/Cmd+R)"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.store.update(cx, |store, cx| store.refresh_all(cx));
                                })),
                        ),
                    ),
            )
            .when(self.show_health_details, |box_el| {
                let mut rows: Vec<gpui::AnyElement> = Vec::new();
                rows.push(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .justify_between()
                        .pt_1()
                        .border_t_1()
                        .border_color(cx.theme().colors().border_variant)
                        .child(
                            Label::new("Dependencies")
                                .size(LabelSize::XSmall)
                                .color(Color::Muted),
                        )
                        .child(
                            Button::new(
                                "health-refresh-btn",
                                if is_refreshing {
                                    "Checking…"
                                } else {
                                    "Refresh"
                                },
                            )
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .disabled(is_refreshing)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.store.update(cx, |store, cx| store.refresh_all(cx));
                            })),
                        )
                        .into_any_element(),
                );
                if let Some(report) = health {
                    for item in &report.items {
                        let (icon, color) = match item.status {
                            HealthItemStatus::Ok => (IconName::Check, Color::Success),
                            HealthItemStatus::Warning => (IconName::Warning, Color::Warning),
                            HealthItemStatus::Missing | HealthItemStatus::Offline => {
                                (IconName::XCircle, Color::Error)
                            }
                        };
                        let right = item
                            .version
                            .as_deref()
                            .map(shorten_version)
                            .unwrap_or_else(|| format!("{:?}", item.status).to_ascii_lowercase());
                        rows.push(
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .gap_0p5()
                                .child(
                                    h_flex()
                                        .w_full()
                                        .min_w_0()
                                        .justify_between()
                                        .gap_1()
                                        .child(
                                            h_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .gap_1()
                                                .child(
                                                    Icon::new(icon)
                                                        .size(IconSize::XSmall)
                                                        .color(color),
                                                )
                                                .child(
                                                    Label::new(item.label.clone())
                                                        .size(LabelSize::XSmall)
                                                        .truncate(),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .max_w(px(90.))
                                                .overflow_hidden()
                                                .child(
                                                    Label::new(right)
                                                        .size(LabelSize::XSmall)
                                                        .buffer_font(cx)
                                                        .color(Color::Muted)
                                                        .truncate(),
                                                ),
                                        ),
                                )
                                .when(item.status != HealthItemStatus::Ok, |entry| {
                                    entry.when_some(item.guidance.clone(), |entry, guidance| {
                                        let guidance_copy = guidance.clone();
                                        let copy_id =
                                            SharedString::from(format!("copy-guide-{}", item.id));
                                        entry.child(
                                            h_flex()
                                                .w_full()
                                                .min_w_0()
                                                .items_start()
                                                .justify_between()
                                                .gap_1()
                                                .child(
                                                    div().flex_1().min_w_0().child(
                                                        Label::new(guidance)
                                                            .size(LabelSize::XSmall)
                                                            .color(Color::Muted),
                                                    ),
                                                )
                                                .child(
                                                    div().flex_shrink_0().child(
                                                        CopyButton::new(copy_id, guidance_copy)
                                                            .icon_size(IconSize::XSmall),
                                                    ),
                                                ),
                                        )
                                    })
                                })
                                .into_any_element(),
                        );
                    }
                }
                box_el.children(rows)
            })
            .into_any_element()
    }

    fn render_drawer_frame(
        &self,
        title: &str,
        body: gpui::Div,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let mut backdrop = gpui::black();
        backdrop.fade_out(0.5);

        div()
            .id("frappe-studio-modal-backdrop")
            .absolute()
            .inset_0()
            .size_full()
            .occlude()
            .bg(backdrop)
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.close_drawer(cx)),
            )
            .child(
                v_flex()
                    .id("frappe-studio-modal-card")
                    .w(px(580.))
                    .max_w_full()
                    .max_h_full()
                    .overflow_hidden()
                    .rounded_lg()
                    .border_1()
                    .border_color(cx.theme().colors().border)
                    .bg(cx.theme().colors().elevated_surface_background)
                    .shadow_lg()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .px_4()
                            .py_3()
                            .border_b_1()
                            .border_color(cx.theme().colors().border_variant)
                            .child(
                                div().flex_1().min_w_0().child(
                                    Label::new(title.to_string())
                                        .size(LabelSize::Default)
                                        .weight(gpui::FontWeight::SEMIBOLD)
                                        .truncate(),
                                ),
                            )
                            .child(
                                div().flex_shrink_0().child(
                                    Button::new("close-drawer", "Close")
                                        .style(ButtonStyle::Subtle)
                                        .size(ButtonSize::Compact)
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.close_drawer(cx)),
                                        ),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .id("frappe-studio-modal-body")
                            .w_full()
                            .min_w_0()
                            .max_h(px(640.))
                            .overflow_y_scroll()
                            .overflow_x_hidden()
                            .p_4()
                            .child(body.w_full().min_w_0()),
                    ),
            )
            .into_any_element()
    }

    fn render_drawer(
        &self,
        bench: Option<&BenchInfo>,
        cx: &mut Context<Self>,
    ) -> Option<gpui::AnyElement> {
        match &self.active_drawer {
            ActiveDrawer::None => None,
            ActiveDrawer::NewBench => {
                let skip_assets = self.new_bench_skip_assets;
                let selected_manager = self.new_bench_manager;
                let is_pilot = selected_manager == BenchManager::Pilot;
                let selected_db = self.new_bench_database;
                let pilot_dir_hint = default_pilot_benches_dir(None)
                    .map(|path| path.display().to_string())
                    .unwrap_or_else(|| "~/pilot/benches".to_string());
                let missing_cli_notice: Option<(String, Option<String>)> = {
                    let target_id = if is_pilot { "pilot" } else { "bench" };
                    self.store.read(cx).health.as_ref().and_then(|report| {
                        report
                            .items
                            .iter()
                            .find(|item| {
                                item.id == target_id && item.status != HealthItemStatus::Ok
                            })
                            .map(|item| {
                                (
                                    item.detail.clone().unwrap_or_else(|| {
                                        format!("`{target_id}` CLI is not installed.")
                                    }),
                                    item.guidance.clone(),
                                )
                            })
                    })
                };
                let parent_picker = self.render_path_picker_row(
                    "browse-new-bench-parent",
                    self.inputs.new_bench_parent.clone(),
                    false,
                    true,
                    "Select parent directory for new bench",
                    cx,
                );
                let branch_presets_row = h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(
                        Label::new("Presets:")
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    )
                    .children(FRAPPE_BRANCH_PRESETS.iter().map(|preset| {
                        let preset_str = *preset;
                        Button::new(
                            SharedString::from(format!("branch-preset-{preset_str}")),
                            preset_str,
                        )
                        .style(ButtonStyle::Outlined)
                        .size(ButtonSize::Compact)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.inputs.new_bench_branch.update(cx, |field, cx| {
                                field.set_text(preset_str, window, cx);
                            });
                        }))
                    }));
                let body = v_flex()
                    .gap_3()
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_1()
                            .child(
                                Label::new("Manager")
                                    .size(LabelSize::XSmall)
                                    .color(Color::Muted),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .p_0p5()
                                    .gap_0p5()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(cx.theme().colors().border_variant)
                                    .bg(cx.theme().colors().surface_background)
                                    .child(
                                        h_flex()
                                            .id("new-bench-mgr-pilot")
                                            .flex_1()
                                            .min_w_0()
                                            .justify_center()
                                            .items_center()
                                            .px_2p5()
                                            .py_1()
                                            .rounded_sm()
                                            .border_1()
                                            .border_color(if is_pilot {
                                                cx.theme().colors().border
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .bg(if is_pilot {
                                                cx.theme().colors().element_selected
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .cursor_pointer()
                                            .when(!is_pilot, |el| {
                                                el.hover(|style| {
                                                    style.bg(cx.theme().colors().element_hover)
                                                })
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.new_bench_manager = BenchManager::Pilot;
                                                cx.notify();
                                            }))
                                            .child(
                                                Label::new("Frappe Pilot (Recommended)")
                                                    .size(LabelSize::Small)
                                                    .weight(if is_pilot {
                                                        gpui::FontWeight::MEDIUM
                                                    } else {
                                                        gpui::FontWeight::NORMAL
                                                    })
                                                    .color(if is_pilot {
                                                        Color::Default
                                                    } else {
                                                        Color::Muted
                                                    })
                                                    .truncate(),
                                            ),
                                    )
                                    .child(
                                        h_flex()
                                            .id("new-bench-mgr-bench")
                                            .flex_1()
                                            .min_w_0()
                                            .justify_center()
                                            .items_center()
                                            .px_2p5()
                                            .py_1()
                                            .rounded_sm()
                                            .border_1()
                                            .border_color(if !is_pilot {
                                                cx.theme().colors().border
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .bg(if !is_pilot {
                                                cx.theme().colors().element_selected
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .cursor_pointer()
                                            .when(is_pilot, |el| {
                                                el.hover(|style| {
                                                    style.bg(cx.theme().colors().element_hover)
                                                })
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.new_bench_manager = BenchManager::Bench;
                                                cx.notify();
                                            }))
                                            .child(
                                                Label::new("Legacy Bench")
                                                    .size(LabelSize::Small)
                                                    .weight(if !is_pilot {
                                                        gpui::FontWeight::MEDIUM
                                                    } else {
                                                        gpui::FontWeight::NORMAL
                                                    })
                                                    .color(if !is_pilot {
                                                        Color::Default
                                                    } else {
                                                        Color::Muted
                                                    })
                                                    .truncate(),
                                            ),
                                    ),
                            ),
                    )
                    .when_some(missing_cli_notice, |form, (detail, guidance)| {
                        let text = match &guidance {
                            Some(hint) => format!("{detail} {hint}"),
                            None => detail,
                        };
                        let mut banner = Banner::new()
                            .severity(Severity::Warning)
                            .wrap_content(true)
                            .child(Label::new(text).size(LabelSize::XSmall));
                        if let Some(hint) = guidance {
                            banner = banner.action_slot(
                                CopyButton::new("copy-missing-cli-hint", hint)
                                    .icon_size(IconSize::XSmall),
                            );
                        }
                        form.child(banner)
                    })
                    .child(div().w_full().min_w_0().child(self.inputs.new_bench_name.clone()))
                    .child(if is_pilot {
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_2p5()
                            .child(
                                div().w_full().min_w_0().child(
                                    Label::new(format!(
                                        "Pilot manages benches in `{pilot_dir_hint}/<name>` with `bench.toml` and `uv`."
                                    ))
                                    .size(LabelSize::XSmall)
                                    .color(Color::Muted),
                                ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .child(self.inputs.new_bench_branch.clone()),
                            )
                            .child(branch_presets_row)
                            .child(
                                v_flex()
                                    .w_full()
                                    .min_w_0()
                                    .gap_1()
                                    .child(
                                        Label::new("Database engine")
                                            .size(LabelSize::XSmall)
                                            .color(Color::Muted),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .p_0p5()
                                            .gap_0p5()
                                            .rounded_md()
                                            .border_1()
                                            .border_color(cx.theme().colors().border_variant)
                                            .bg(cx.theme().colors().surface_background)
                                            .children(["mariadb", "postgres", "sqlite"].into_iter().map(
                                                |engine| {
                                                    let active = selected_db == engine;
                                                    h_flex()
                                                        .id(SharedString::from(format!(
                                                            "pilot-db-{engine}"
                                                        )))
                                                        .flex_1()
                                                        .min_w_0()
                                                        .justify_center()
                                                        .items_center()
                                                        .px_2()
                                                        .py_1()
                                                        .rounded_sm()
                                                        .border_1()
                                                        .border_color(if active {
                                                            cx.theme().colors().border
                                                        } else {
                                                            gpui::transparent_black()
                                                        })
                                                        .bg(if active {
                                                            cx.theme().colors().element_selected
                                                        } else {
                                                            gpui::transparent_black()
                                                        })
                                                        .cursor_pointer()
                                                        .when(!active, |el| {
                                                            el.hover(|style| {
                                                                style.bg(
                                                                    cx.theme().colors().element_hover,
                                                                )
                                                            })
                                                        })
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            this.new_bench_database = engine;
                                                            cx.notify();
                                                        }))
                                                        .child(
                                                            Label::new(engine)
                                                                .size(LabelSize::XSmall)
                                                                .weight(if active {
                                                                    gpui::FontWeight::MEDIUM
                                                                } else {
                                                                    gpui::FontWeight::NORMAL
                                                                })
                                                                .color(if active {
                                                                    Color::Default
                                                                } else {
                                                                    Color::Muted
                                                                })
                                                                .truncate(),
                                                        )
                                                },
                                            )),
                                    )
                                    .child(
                                        Label::new(
                                            "MariaDB (ERPNext default) · Postgres · SQLite (zero-daemon local dev)",
                                        )
                                        .size(LabelSize::XSmall)
                                        .color(Color::Muted),
                                    ),
                            )
                    } else {
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_2p5()
                            .child(parent_picker)
                            .child(
                                h_flex()
                                    .w_full()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(200.))
                                            .child(self.inputs.new_bench_branch.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(200.))
                                            .child(self.inputs.new_bench_python.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(200.))
                                            .child(self.inputs.new_bench_node.clone()),
                                    ),
                            )
                            .child(branch_presets_row)
                    })
                    .child(
                        Checkbox::new(
                            "new-bench-skip-assets",
                            if skip_assets {
                                ToggleState::Selected
                            } else {
                                ToggleState::Unselected
                            },
                        )
                        .label(if is_pilot {
                            "Skip frontend build (--skip-frontend)"
                        } else {
                            "Skip asset build (--skip-assets)"
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.new_bench_skip_assets = !this.new_bench_skip_assets;
                            cx.notify();
                        })),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap_2()
                            .pt_3()
                            .border_t_1()
                            .border_color(cx.theme().colors().border_variant)
                            .child(
                                Button::new("cancel-new-bench", "Cancel")
                                    .style(ButtonStyle::Subtle)
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.close_drawer(cx)),
                                    ),
                            )
                            .child(
                                Button::new(
                                    "submit-new-bench",
                                    if is_pilot {
                                        "Create Pilot Bench"
                                    } else {
                                        "Create Legacy Bench"
                                    },
                                )
                                .style(ButtonStyle::Tinted(TintColor::Accent))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let name = this.inputs.new_bench_name.read(cx).text(cx);
                                    if let Err(error) = validate_bench_name(&name) {
                                        this.inputs.new_bench_name.update(cx, |field, cx| {
                                            field.set_error(Some(error.to_string()), cx);
                                        });
                                        return;
                                    }
                                    let parent_raw =
                                        this.inputs.new_bench_parent.read(cx).text(cx);
                                    if this.new_bench_manager == BenchManager::Bench
                                        && parent_raw.trim().is_empty()
                                    {
                                        this.inputs.new_bench_parent.update(cx, |field, cx| {
                                            field.set_error(
                                                Some("Parent directory cannot be empty."),
                                                cx,
                                            );
                                        });
                                        return;
                                    }
                                    let input = CreateBenchInput {
                                        manager: this.new_bench_manager,
                                        name,
                                        parent_dir: PathBuf::from(parent_raw.trim()),
                                        branch: this.inputs.new_bench_branch.read(cx).text(cx),
                                        database: (this.new_bench_manager == BenchManager::Pilot)
                                            .then(|| this.new_bench_database.to_string()),
                                        python_version: non_empty(
                                            this.inputs.new_bench_python.read(cx).text(cx),
                                        ),
                                        node_version: non_empty(
                                            this.inputs.new_bench_node.read(cx).text(cx),
                                        ),
                                        skip_assets: this.new_bench_skip_assets,
                                    };
                                    this.close_drawer(cx);
                                    this.active_tab = DashboardTab::Activity;
                                    this.store.update(cx, |store, cx| {
                                        store.create_new_bench(input, cx);
                                    });
                                })),
                            ),
                    );
                Some(self.render_drawer_frame("Create New Frappe Bench", body, cx))
            }
            ActiveDrawer::AddExistingBench => {
                let bench_picker = self.render_path_picker_row(
                    "browse-existing-bench",
                    self.inputs.existing_bench_path.clone(),
                    false,
                    true,
                    "Select existing Frappe bench directory",
                    cx,
                );
                let body = v_flex()
                    .gap_2p5()
                    .child(
                        div().w_full().min_w_0().child(
                            Label::new("Existing benches are never mutated on registration.")
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        ),
                    )
                    .child(bench_picker)
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap_2()
                            .pt_3()
                            .border_t_1()
                            .border_color(cx.theme().colors().border_variant)
                            .child(
                                Button::new("cancel-existing-bench", "Cancel")
                                    .style(ButtonStyle::Subtle)
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.close_drawer(cx)),
                                    ),
                            )
                            .child(
                                Button::new("submit-existing-bench", "Add Bench")
                                    .style(ButtonStyle::Tinted(TintColor::Accent))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let path =
                                            this.inputs.existing_bench_path.read(cx).text(cx);
                                        let trimmed = path.trim();
                                        if trimmed.is_empty() {
                                            this.inputs.existing_bench_path.update(
                                                cx,
                                                |field, cx| {
                                                    field.set_error(
                                                        Some("Select or enter a bench directory."),
                                                        cx,
                                                    );
                                                },
                                            );
                                            return;
                                        }
                                        this.close_drawer(cx);
                                        this.store.update(cx, |store, cx| {
                                            store.add_manual_bench(path, cx);
                                        });
                                    })),
                            ),
                    );
                Some(self.render_drawer_frame("Register Existing Bench", body, cx))
            }
            ActiveDrawer::DbCredentials => {
                let has_saved = self.store.read(cx).has_saved_db_password;
                let body = v_flex()
                    .gap_2p5()
                    .child(
                        div().w_full().min_w_0().child(
                            Label::new(if has_saved {
                                "A MariaDB root password is saved in the system keychain. Enter a new one to update it."
                            } else {
                                "Stored securely in your system keychain via Benchpress credentials provider."
                            })
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                        ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(200.))
                                    .child(self.inputs.db_username.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(200.))
                                    .child(self.inputs.db_password.clone()),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .flex_wrap()
                            .gap_2()
                            .pt_3()
                            .border_t_1()
                            .border_color(cx.theme().colors().border_variant)
                            .when(has_saved, |row| {
                                row.child(
                                    Button::new("clear-db-creds", "Clear Saved")
                                        .style(ButtonStyle::Subtle)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.close_drawer(cx);
                                            this.store.update(cx, |store, cx| {
                                                store.clear_db_password(cx);
                                            });
                                        })),
                                )
                            })
                            .child(
                                Button::new("cancel-db-creds", "Cancel")
                                    .style(ButtonStyle::Subtle)
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.close_drawer(cx)),
                                    ),
                            )
                            .child(
                                Button::new("save-db-creds", "Save Password")
                                    .style(ButtonStyle::Tinted(TintColor::Accent))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let user = non_empty(
                                            this.inputs.db_username.read(cx).text(cx),
                                        );
                                        let pass = this.inputs.db_password.read(cx).text(cx);
                                        if pass.is_empty() {
                                            this.inputs.db_password.update(cx, |field, cx| {
                                                field.set_error(
                                                    Some("MariaDB root password cannot be empty."),
                                                    cx,
                                                );
                                            });
                                            return;
                                        }
                                        this.inputs.db_password.update(cx, |field, cx| {
                                            field.clear(window, cx);
                                        });
                                        this.close_drawer(cx);
                                        this.store.update(cx, |store, cx| {
                                            store.save_db_password(user, pass, cx);
                                        });
                                    })),
                            ),
                    );
                Some(self.render_drawer_frame("MariaDB Root Credentials", body, cx))
            }
            ActiveDrawer::NewSite => {
                let bench_ref = bench?;
                let bench_path = bench_ref.realpath.clone();
                let needs_db_password = bench_ref.manager == BenchManager::Bench
                    && FrappeStudioSettings::get_global(cx).mariadb_auth_mode
                        == MariadbAuthMode::Password
                    && !self.store.read(cx).has_saved_db_password;
                let installable_apps: Vec<String> = bench_ref
                    .apps
                    .iter()
                    .filter(|app| app.name != "frappe")
                    .map(|app| app.name.clone())
                    .collect();
                let selected_apps = self.new_site_selected_apps.clone();
                let body = v_flex()
                    .gap_2p5()
                    .when(needs_db_password, |form| {
                        form.child(
                            Banner::new()
                                .severity(Severity::Warning)
                                .wrap_content(true)
                                .child(
                                    Label::new(
                                        "MariaDB root password is not saved yet (required for legacy benches).",
                                    )
                                    .size(LabelSize::XSmall),
                                )
                                .action_slot(
                                    Button::new("new-site-set-db", "Set DB Credentials")
                                        .style(ButtonStyle::Outlined)
                                        .size(ButtonSize::Compact)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_drawer(
                                                ActiveDrawer::DbCredentials,
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        )
                    })
                    .child(
                        div().w_full().min_w_0().child(
                            Label::new("Use `*.localhost` (e.g. demo.localhost) for zero /etc/hosts setup. developer_mode is enabled automatically.")
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(200.))
                                    .child(self.inputs.site_name.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(200.))
                                    .child(self.inputs.site_admin_password.clone()),
                            ),
                    )
                    .when(!installable_apps.is_empty(), |form| {
                        form.child(
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    Label::new("Install bench apps")
                                        .size(LabelSize::XSmall)
                                        .color(Color::Muted),
                                )
                                .child(
                                    h_flex().w_full().flex_wrap().gap_1().children(
                                        installable_apps.into_iter().map(|app_name| {
                                            let is_selected = selected_apps.contains(&app_name);
                                            let toggle_name = app_name.clone();
                                            Button::new(
                                                SharedString::from(format!(
                                                    "new-site-app-chip-{app_name}"
                                                )),
                                                app_name,
                                            )
                                            .style(ButtonStyle::Outlined)
                                            .toggle_state(is_selected)
                                            .selected_style(ButtonStyle::Tinted(TintColor::Accent))
                                            .size(ButtonSize::Compact)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                if !this.new_site_selected_apps.remove(&toggle_name)
                                                {
                                                    this.new_site_selected_apps
                                                        .insert(toggle_name.clone());
                                                }
                                                cx.notify();
                                            }))
                                        }),
                                    ),
                                ),
                        )
                    })
                    .child(div().w_full().min_w_0().child(self.inputs.site_install_apps.clone()))
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap_2()
                            .pt_3()
                            .border_t_1()
                            .border_color(cx.theme().colors().border_variant)
                            .child(
                                Button::new("cancel-new-site", "Cancel")
                                    .style(ButtonStyle::Subtle)
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.close_drawer(cx)),
                                    ),
                            )
                            .child(
                                Button::new("submit-new-site", "Create Site")
                                    .style(ButtonStyle::Tinted(TintColor::Accent))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        let site_name =
                                            this.inputs.site_name.read(cx).text(cx);
                                        if let Err(error) = validate_site_name(&site_name) {
                                            this.inputs.site_name.update(cx, |field, cx| {
                                                field.set_error(Some(error.to_string()), cx);
                                            });
                                            return;
                                        }
                                        let admin_password = this
                                            .inputs
                                            .site_admin_password
                                            .read(cx)
                                            .text(cx);
                                        if admin_password.is_empty() {
                                            this.inputs.site_admin_password.update(
                                                cx,
                                                |field, cx| {
                                                    field.set_error(
                                                        Some("Administrator password cannot be empty."),
                                                        cx,
                                                    );
                                                },
                                            );
                                            return;
                                        }
                                        let mut install_apps: Vec<String> = this
                                            .new_site_selected_apps
                                            .iter()
                                            .cloned()
                                            .collect();
                                        install_apps.sort();
                                        for extra in this
                                            .inputs
                                            .site_install_apps
                                            .read(cx)
                                            .text(cx)
                                            .split(',')
                                            .map(str::trim)
                                            .filter(|item| !item.is_empty())
                                        {
                                            if !install_apps.iter().any(|existing| existing == extra)
                                            {
                                                install_apps.push(extra.to_string());
                                            }
                                        }
                                        let input = CreateSiteInput {
                                            site_name,
                                            admin_password,
                                            install_apps,
                                        };
                                        this.inputs.site_admin_password.update(cx, |field, cx| {
                                            field.clear(window, cx);
                                        });
                                        this.close_drawer(cx);
                                        this.active_tab = DashboardTab::Activity;
                                        this.store.update(cx, |store, cx| {
                                            store.create_site_action(bench_path.clone(), input, cx);
                                        });
                                    })),
                            ),
                    );
                Some(self.render_drawer_frame("Create New Site", body, cx))
            }
            ActiveDrawer::RestoreSite { site_name } => {
                let bench_ref = bench?;
                let bench_path = bench_ref.realpath.clone();
                let needs_db_password = bench_ref.manager == BenchManager::Bench
                    && FrappeStudioSettings::get_global(cx).mariadb_auth_mode
                        == MariadbAuthMode::Password
                    && !self.store.read(cx).has_saved_db_password;
                let site_name = site_name.clone();
                let db_picker = self.render_path_picker_row(
                    "browse-restore-db",
                    self.inputs.restore_db_path.clone(),
                    true,
                    false,
                    "Select Frappe SQL backup (.sql or .sql.gz)",
                    cx,
                );
                let public_picker = self.render_path_picker_row(
                    "browse-restore-public",
                    self.inputs.restore_public_files.clone(),
                    true,
                    false,
                    "Select public files archive (.tar)",
                    cx,
                );
                let private_picker = self.render_path_picker_row(
                    "browse-restore-private",
                    self.inputs.restore_private_files.clone(),
                    true,
                    false,
                    "Select private files archive (.tar)",
                    cx,
                );
                let title = format!("Restore Site: {site_name}");
                let body = v_flex()
                    .gap_2p5()
                    .when(needs_db_password, |form| {
                        form.child(
                            Banner::new()
                                .severity(Severity::Warning)
                                .wrap_content(true)
                                .child(
                                    Label::new(
                                        "MariaDB root password is not saved yet (required for legacy benches).",
                                    )
                                    .size(LabelSize::XSmall),
                                )
                                .action_slot(
                                    Button::new("restore-site-set-db", "Set DB Credentials")
                                        .style(ButtonStyle::Outlined)
                                        .size(ButtonSize::Compact)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_drawer(
                                                ActiveDrawer::DbCredentials,
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        )
                    })
                    .child(db_picker)
                    .child(public_picker)
                    .child(private_picker)
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap_2()
                            .pt_3()
                            .border_t_1()
                            .border_color(cx.theme().colors().border_variant)
                            .child(
                                Button::new("cancel-restore-site", "Cancel")
                                    .style(ButtonStyle::Subtle)
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.close_drawer(cx)),
                                    ),
                            )
                            .child(
                                Button::new("submit-restore-site", "Restore Database & Files")
                                    .style(ButtonStyle::Tinted(TintColor::Accent))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let db_raw =
                                            this.inputs.restore_db_path.read(cx).text(cx);
                                        if db_raw.trim().is_empty() {
                                            this.inputs.restore_db_path.update(cx, |field, cx| {
                                                field.set_error(
                                                    Some("Select a .sql or .sql.gz backup file."),
                                                    cx,
                                                );
                                            });
                                            return;
                                        }
                                        let input = RestoreSiteInput {
                                            site_name: site_name.clone(),
                                            db_backup_path: PathBuf::from(db_raw.trim()),
                                            public_files_path: non_empty(
                                                this.inputs.restore_public_files.read(cx).text(cx),
                                            )
                                            .map(PathBuf::from),
                                            private_files_path: non_empty(
                                                this.inputs.restore_private_files.read(cx).text(cx),
                                            )
                                            .map(PathBuf::from),
                                        };
                                        this.close_drawer(cx);
                                        this.active_tab = DashboardTab::Activity;
                                        this.store.update(cx, |store, cx| {
                                            store.restore_site_action(
                                                bench_path.clone(),
                                                input,
                                                cx,
                                            );
                                        });
                                    })),
                            ),
                    );
                Some(self.render_drawer_frame(&title, body, cx))
            }
            ActiveDrawer::DropSite { site_name } => {
                let bench_ref = bench?;
                let bench_path = bench_ref.realpath.clone();
                let needs_db_password = bench_ref.manager == BenchManager::Bench
                    && FrappeStudioSettings::get_global(cx).mariadb_auth_mode
                        == MariadbAuthMode::Password
                    && !self.store.read(cx).has_saved_db_password;
                let site_name = site_name.clone();
                let backup_before_drop = self.drop_backup_before_drop;
                let confirmed =
                    self.inputs.drop_confirm.read(cx).text(cx).trim() == site_name.as_str();
                let title = format!("Drop Site: {site_name}");
                let warning_text = format!(
                    "This permanently deletes site `{site_name}` and its database. Type `{site_name}` below to confirm."
                );
                let body = v_flex()
                    .gap_2p5()
                    .when(needs_db_password, |form| {
                        form.child(
                            Banner::new()
                                .severity(Severity::Warning)
                                .wrap_content(true)
                                .child(
                                    Label::new(
                                        "MariaDB root password is not saved yet (required for legacy benches).",
                                    )
                                    .size(LabelSize::XSmall),
                                )
                                .action_slot(
                                    Button::new("drop-site-set-db", "Set DB Credentials")
                                        .style(ButtonStyle::Outlined)
                                        .size(ButtonSize::Compact)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.open_drawer(
                                                ActiveDrawer::DbCredentials,
                                                window,
                                                cx,
                                            );
                                        })),
                                ),
                        )
                    })
                    .child(
                        Banner::new()
                            .severity(Severity::Warning)
                            .wrap_content(true)
                            .child(Label::new(warning_text).size(LabelSize::Small)),
                    )
                    .child(div().w_full().min_w_0().child(self.inputs.drop_confirm.clone()))
                    .child(
                        Checkbox::new(
                            "drop-backup-checkbox",
                            if backup_before_drop {
                                ToggleState::Selected
                            } else {
                                ToggleState::Unselected
                            },
                        )
                        .label("Create backup before dropping")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.drop_backup_before_drop = !this.drop_backup_before_drop;
                            cx.notify();
                        })),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap_2()
                            .pt_3()
                            .border_t_1()
                            .border_color(cx.theme().colors().border_variant)
                            .child(
                                Button::new("cancel-drop-site", "Cancel")
                                    .style(ButtonStyle::Subtle)
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.close_drawer(cx)),
                                    ),
                            )
                            .child(
                                Button::new("submit-drop-site", "Drop Site Permanently")
                                    .style(ButtonStyle::Tinted(TintColor::Error))
                                    .disabled(!confirmed)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let input = DropSiteInput {
                                            site_name: site_name.clone(),
                                            backup_before_drop: this.drop_backup_before_drop,
                                        };
                                        this.close_drawer(cx);
                                        this.active_tab = DashboardTab::Activity;
                                        this.store.update(cx, |store, cx| {
                                            store.drop_site_action(bench_path.clone(), input, cx);
                                        });
                                    })),
                            ),
                    );
                Some(self.render_drawer_frame(&title, body, cx))
            }
            ActiveDrawer::CreateApp => {
                let bench_ref = bench?;
                let bench_path = bench_ref.realpath.clone();
                let bench_sites: Vec<String> =
                    bench_ref.sites.iter().map(|s| s.name.clone()).collect();
                let selected_target = self.create_app_target_site.clone();
                let git_repo = self.create_app_git_repo;
                let gh_workflow = self.create_app_github_workflow;
                let body = v_flex()
                    .gap_2p5()
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(200.))
                                    .child(self.inputs.app_name.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(200.))
                                    .child(self.inputs.app_title.clone()),
                            ),
                    )
                    .child(div().w_full().min_w_0().child(self.inputs.app_description.clone()))
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(200.))
                                    .child(self.inputs.app_publisher.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(200.))
                                    .child(self.inputs.app_email.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(140.))
                                    .child(self.inputs.app_license.clone()),
                            ),
                    )
                    .when(!bench_sites.is_empty(), |form| {
                        form.child(
                            v_flex()
                                .w_full()
                                .min_w_0()
                                .gap_1()
                                .child(
                                    Label::new("Install on site (optional)")
                                        .size(LabelSize::XSmall)
                                        .color(Color::Muted),
                                )
                                .child(
                                    h_flex()
                                        .w_full()
                                        .flex_wrap()
                                        .gap_1()
                                        .child(
                                            Button::new("create-app-site-none", "None")
                                                .style(ButtonStyle::Outlined)
                                                .toggle_state(selected_target.is_none())
                                                .selected_style(ButtonStyle::Tinted(
                                                    TintColor::Accent,
                                                ))
                                                .size(ButtonSize::Compact)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.create_app_target_site = None;
                                                    cx.notify();
                                                })),
                                        )
                                        .children(bench_sites.into_iter().map(|site_name| {
                                            let is_selected =
                                                selected_target.as_deref() == Some(site_name.as_str());
                                            let pick_site = site_name.clone();
                                            Button::new(
                                                SharedString::from(format!(
                                                    "create-app-site-{site_name}"
                                                )),
                                                site_name,
                                            )
                                            .style(ButtonStyle::Outlined)
                                            .toggle_state(is_selected)
                                            .selected_style(ButtonStyle::Tinted(TintColor::Accent))
                                            .size(ButtonSize::Compact)
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.create_app_target_site =
                                                    Some(pick_site.clone());
                                                cx.notify();
                                            }))
                                        })),
                                ),
                        )
                    })
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .gap_3()
                            .child(
                                Checkbox::new(
                                    "create-app-git",
                                    if git_repo {
                                        ToggleState::Selected
                                    } else {
                                        ToggleState::Unselected
                                    },
                                )
                                .label("Initialize Git repo")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.create_app_git_repo = !this.create_app_git_repo;
                                    cx.notify();
                                })),
                            )
                            .child(
                                Checkbox::new(
                                    "create-app-ci",
                                    if gh_workflow {
                                        ToggleState::Selected
                                    } else {
                                        ToggleState::Unselected
                                    },
                                )
                                .label("Include GitHub Actions workflow")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.create_app_github_workflow =
                                        !this.create_app_github_workflow;
                                    cx.notify();
                                })),
                            ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap_2()
                            .pt_3()
                            .border_t_1()
                            .border_color(cx.theme().colors().border_variant)
                            .child(
                                Button::new("cancel-create-app", "Cancel")
                                    .style(ButtonStyle::Subtle)
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.close_drawer(cx)),
                                    ),
                            )
                            .child(
                                Button::new("submit-create-app", "Create App")
                                    .style(ButtonStyle::Tinted(TintColor::Accent))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let app_name =
                                            this.inputs.app_name.read(cx).text(cx);
                                        if let Err(error) = validate_app_name(&app_name) {
                                            this.inputs.app_name.update(cx, |field, cx| {
                                                field.set_error(Some(error.to_string()), cx);
                                            });
                                            return;
                                        }
                                        let input = CreateAppInput {
                                            app_name,
                                            app_title: this.inputs.app_title.read(cx).text(cx),
                                            app_description: this
                                                .inputs
                                                .app_description
                                                .read(cx)
                                                .text(cx),
                                            app_publisher: this
                                                .inputs
                                                .app_publisher
                                                .read(cx)
                                                .text(cx),
                                            app_email: this.inputs.app_email.read(cx).text(cx),
                                            app_license: this.inputs.app_license.read(cx).text(cx),
                                            create_git_repo: this.create_app_git_repo,
                                            create_github_workflow: this.create_app_github_workflow,
                                            target_site: this.create_app_target_site.clone(),
                                        };
                                        this.close_drawer(cx);
                                        this.active_tab = DashboardTab::Activity;
                                        this.store.update(cx, |store, cx| {
                                            store.create_app_action(bench_path.clone(), input, cx);
                                        });
                                    })),
                            ),
                    );
                Some(self.render_drawer_frame("Create Custom Frappe App", body, cx))
            }
            ActiveDrawer::GetApp => {
                let bench_path = bench?.realpath.clone();
                let default_branch = bench.and_then(|b| b.frappe_branch.clone());
                let body = v_flex()
                    .gap_2p5()
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .gap_1()
                            .children(APP_PRESETS.iter().map(|preset| {
                                let repo = preset.repo_url;
                                let branch_hint = default_branch.clone();
                                Button::new(
                                    SharedString::from(format!("preset-{}", preset.name)),
                                    preset.label,
                                )
                                .style(ButtonStyle::Outlined)
                                .size(ButtonSize::Compact)
                                .tooltip(Tooltip::text(preset.description))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.inputs.get_app_source.update(cx, |field, cx| {
                                        field.set_text(repo, window, cx);
                                    });
                                    if let Some(branch) = &branch_hint {
                                        this.inputs.get_app_branch.update(cx, |field, cx| {
                                            field.set_text(branch, window, cx);
                                        });
                                    }
                                }))
                            })),
                    )
                    .child(div().w_full().min_w_0().child(self.inputs.get_app_source.clone()))
                    .child(div().w_full().min_w_0().child(self.inputs.get_app_branch.clone()))
                    .child(
                        h_flex()
                            .w_full()
                            .justify_end()
                            .gap_2()
                            .pt_3()
                            .border_t_1()
                            .border_color(cx.theme().colors().border_variant)
                            .child(
                                Button::new("cancel-get-app", "Cancel")
                                    .style(ButtonStyle::Subtle)
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.close_drawer(cx)),
                                    ),
                            )
                            .child(
                                Button::new("submit-get-app", "Fetch App")
                                    .style(ButtonStyle::Tinted(TintColor::Accent))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let source =
                                            this.inputs.get_app_source.read(cx).text(cx);
                                        if source.trim().is_empty() {
                                            this.inputs.get_app_source.update(cx, |field, cx| {
                                                field.set_error(
                                                    Some("Enter a Git URL or pick a preset above."),
                                                    cx,
                                                );
                                            });
                                            return;
                                        }
                                        let input = GetAppInput {
                                            source,
                                            branch: non_empty(
                                                this.inputs.get_app_branch.read(cx).text(cx),
                                            ),
                                        };
                                        this.close_drawer(cx);
                                        this.active_tab = DashboardTab::Activity;
                                        this.store.update(cx, |store, cx| {
                                            store.get_app_action(bench_path.clone(), input, cx);
                                        });
                                    })),
                            ),
                    );
                Some(self.render_drawer_frame("Get Existing App", body, cx))
            }
        }
    }

    fn render_bench_header(&self, bench: &BenchInfo, cx: &mut Context<Self>) -> impl IntoElement {
        let is_running = bench.status.is_running();
        let is_pilot = bench.manager == BenchManager::Pilot;
        let is_busy = self.store.read(cx).is_busy;
        let needs_pilot_init =
            is_pilot && bench.python_path.is_none() && bench.sites.is_empty();
        let bench_for_start = bench.realpath.clone();
        let bench_for_debug = bench.realpath.clone();
        let bench_for_init = bench.realpath.clone();
        let bench_for_stop = bench.realpath.clone();
        let bench_for_logs = bench.clone();
        let bench_for_migrate = bench.realpath.clone();
        let bench_for_build = bench.realpath.clone();
        let bench_for_cache = bench.realpath.clone();
        let bench_for_debugger = bench.realpath.clone();
        let bench_for_unregister = bench.path.clone();
        let path_to_copy = bench.path.display().to_string();
        let first_site_url = bench
            .sites
            .first()
            .map(|site| site_browser_url(&site.name, bench.ports));
        let admin_url = bench.admin_url.clone();
        let is_manual = bench.source == BenchSource::Manual;

        let mut meta_pills: Vec<gpui::AnyElement> = Vec::new();
        if let Some(branch) = &bench.frappe_branch {
            let label = match &bench.frappe_version {
                Some(version) => format!("{branch} · {version}"),
                None => branch.clone(),
            };
            meta_pills.push(mono_pill(label, Color::Default, cx));
        }
        if let Some(db_type) = &bench.db_type {
            meta_pills.push(mono_pill(format!("DB: {db_type}"), Color::Muted, cx));
        }
        if let Some(python_path) = &bench.python_path {
            meta_pills.push(mono_pill(
                format!("Python: {}", format_short_path(python_path)),
                Color::Muted,
                cx,
            ));
        }
        let node_pill = if let Some(override_ver) = &bench.node_version_override {
            format!("Node v{override_ver} (override)")
        } else if let Some(node_path) = &bench.node_path {
            format!("Node: {}", format_short_path(node_path))
        } else {
            "Node: system PATH".to_string()
        };
        meta_pills.push(mono_pill(node_pill, Color::Muted, cx));
        if let Some(ports) = bench.ports {
            meta_pills.push(mono_pill(
                format!("Web :{}", ports.webserver_port),
                Color::Muted,
                cx,
            ));
            meta_pills.push(mono_pill(
                format!("SocketIO :{}", ports.socketio_port),
                Color::Muted,
                cx,
            ));
        }
        if bench.is_slow_wsl_mount {
            meta_pills.push(pill("/mnt/* WSL2 mount", Color::Warning, cx));
        }

        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .pb_3()
            .border_b_1()
            .border_color(cx.theme().colors().border)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .justify_between()
                    .items_start()
                    .gap_3()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(240.))
                            .gap_1()
                            .child(
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .flex_wrap()
                                    .gap_2()
                                    .child(
                                        Label::new(bench.name.clone())
                                            .size(LabelSize::Large)
                                            .weight(gpui::FontWeight::SEMIBOLD),
                                    )
                                    .child(pill(
                                        bench.manager.label(),
                                        if is_pilot {
                                            Color::Accent
                                        } else {
                                            Color::Muted
                                        },
                                        cx,
                                    ))
                                    .child(
                                        h_flex()
                                            .flex_shrink_0()
                                            .gap_1()
                                            .px_2()
                                            .py_0p5()
                                            .rounded_sm()
                                            .border_1()
                                            .border_color(cx.theme().colors().border_variant)
                                            .bg(cx.theme().colors().element_background)
                                            .child(
                                                Icon::new(bench_status_icon(bench.status))
                                                    .size(IconSize::XSmall)
                                                    .color(status_color(bench.status)),
                                            )
                                            .child(
                                                Label::new(bench.status.label())
                                                    .size(LabelSize::XSmall)
                                                    .color(status_color(bench.status)),
                                            ),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div().max_w_full().min_w_0().overflow_hidden().child(
                                            Label::new(bench.path.display().to_string())
                                                .size(LabelSize::XSmall)
                                                .color(Color::Muted)
                                                .buffer_font(cx)
                                                .truncate_middle(),
                                        ),
                                    )
                                    .child(
                                        div().flex_shrink_0().child(
                                            CopyButton::new(
                                                "bench-header-copy-path",
                                                path_to_copy,
                                            )
                                            .icon_size(IconSize::XSmall)
                                            .tooltip_label("Copy bench path"),
                                        ),
                                    ),
                            )
                            .child(h_flex().w_full().flex_wrap().gap_1().children(meta_pills)),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .flex_wrap()
                            .gap_1p5()
                            .when(!is_running, |bar| {
                                bar.child(
                                    Button::new("bench-start", "Start")
                                        .style(ButtonStyle::Tinted(TintColor::Success))
                                        .disabled(is_busy)
                                        .loading(is_busy)
                                        .start_icon(
                                            Icon::new(IconName::PlayFilled).size(IconSize::Small),
                                        )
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
                                .when(!is_pilot, |bar| {
                                    bar.child(
                                        Button::new("bench-debug-start", "Debug Mode")
                                            .style(ButtonStyle::Outlined)
                                            .disabled(is_busy)
                                            .start_icon(
                                                Icon::new(IconName::Debug).size(IconSize::Small),
                                            )
                                            .tooltip(Tooltip::text(
                                                "Start redis, workers, socketio, and watch without web so Debugpy can bind webserver_port",
                                            ))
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
                                .when(needs_pilot_init, |bar| {
                                    bar.child(
                                        Button::new("bench-pilot-init", "Initialize")
                                            .style(ButtonStyle::Outlined)
                                            .disabled(is_busy)
                                            .start_icon(
                                                Icon::new(IconName::Settings).size(IconSize::Small),
                                            )
                                            .tooltip(Tooltip::text(
                                                "Run `pilot -b <name> init` to initialize this Pilot bench",
                                            ))
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.active_tab = DashboardTab::Activity;
                                                this.store.update(cx, |store, cx| {
                                                    store.init_pilot_bench_action(
                                                        bench_for_init.clone(),
                                                        cx,
                                                    );
                                                });
                                            })),
                                    )
                                })
                            })
                            .when(is_running, |bar| {
                                bar.child(
                                    Button::new("bench-stop", "Stop")
                                        .style(ButtonStyle::Tinted(TintColor::Error))
                                        .disabled(is_busy)
                                        .start_icon(Icon::new(IconName::Stop).size(IconSize::Small))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.store.update(cx, |store, cx| {
                                                store.stop_bench(bench_for_stop.clone(), cx);
                                            });
                                        })),
                                )
                            })
                            .when_some(admin_url, |bar, url| {
                                bar.child(
                                    Button::new("bench-pilot-admin", "Admin UI")
                                        .style(ButtonStyle::Outlined)
                                        .start_icon(
                                            Icon::new(IconName::Server).size(IconSize::Small),
                                        )
                                        .tooltip(Tooltip::text(format!(
                                            "Open Pilot Admin UI ({url})"
                                        )))
                                        .on_click(move |_, _, cx| {
                                            cx.open_url(&url);
                                        }),
                                )
                            })
                            .child(
                                Button::new("bench-logs", "Logs")
                                    .style(ButtonStyle::Outlined)
                                    .start_icon(
                                        Icon::new(IconName::Terminal).size(IconSize::Small),
                                    )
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
                            )
                            .child({
                                let url_opt = first_site_url.clone();
                                Button::new("bench-open-browser", "Open in Browser")
                                    .style(ButtonStyle::Outlined)
                                    .disabled(url_opt.is_none())
                                    .start_icon(
                                        Icon::new(IconName::ArrowUpRight).size(IconSize::Small),
                                    )
                                    .tooltip(Tooltip::text(
                                        url_opt
                                            .as_ref()
                                            .map(|url| format!("Open {url}"))
                                            .unwrap_or_else(|| {
                                                "Create a site before opening in browser"
                                                    .to_string()
                                            }),
                                    ))
                                    .on_click(move |_, _, cx| {
                                        if let Some(url) = &url_opt {
                                            cx.open_url(url);
                                        }
                                    })
                            }),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(
                        Button::new("bench-migrate", "Migrate All")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .disabled(is_busy)
                            .start_icon(Icon::new(IconName::RotateCw).size(IconSize::XSmall))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.active_tab = DashboardTab::Activity;
                                this.store.update(cx, |store, cx| {
                                    store.run_bench_cli_action(
                                        bench_for_migrate.clone(),
                                        "Migrate all sites",
                                        vec!["--site".into(), "all".into(), "migrate".into()],
                                        cx,
                                    );
                                });
                            })),
                    )
                    .child(
                        Button::new("bench-build", "Build Assets")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .disabled(is_busy)
                            .start_icon(Icon::new(IconName::ToolHammer).size(IconSize::XSmall))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.active_tab = DashboardTab::Activity;
                                this.store.update(cx, |store, cx| {
                                    store.build_assets_action(bench_for_build.clone(), cx);
                                });
                            })),
                    )
                    .child(
                        Button::new("bench-clear-cache", "Clear Cache")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .disabled(is_busy)
                            .start_icon(Icon::new(IconName::Eraser).size(IconSize::XSmall))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.active_tab = DashboardTab::Activity;
                                this.store.update(cx, |store, cx| {
                                    store.run_bench_cli_action(
                                        bench_for_cache.clone(),
                                        "Clear cache",
                                        vec!["--site".into(), "all".into(), "clear-cache".into()],
                                        cx,
                                    );
                                });
                            })),
                    )
                    .child(
                        Button::new("bench-setup-debugger", "Setup Debugger")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .disabled(is_busy)
                            .start_icon(Icon::new(IconName::Debug).size(IconSize::XSmall))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.store.update(cx, |store, cx| {
                                    store.setup_debugger_action(bench_for_debugger.clone(), cx);
                                });
                            })),
                    )
                    .when(is_manual, |bar| {
                        bar.child(
                            div().ml_auto().child(
                                Button::new("bench-unregister", "Unregister Bench")
                                    .style(ButtonStyle::Subtle)
                                    .size(ButtonSize::Compact)
                                    .color(Color::Error)
                                    .disabled(is_busy)
                                    .start_icon(
                                        Icon::new(IconName::Trash)
                                            .size(IconSize::XSmall)
                                            .color(Color::Error),
                                    )
                                    .tooltip(Tooltip::text(
                                        "Remove from Benchpress registry (files on disk are untouched)",
                                    ))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |store, cx| {
                                            store.unregister_manual_bench(
                                                bench_for_unregister.clone(),
                                                cx,
                                            );
                                        });
                                    })),
                            ),
                        )
                    }),
            )
            .when_some(bench.diagnostic.clone(), |header, diag| {
                header.child(
                    Banner::new()
                        .severity(Severity::Warning)
                        .wrap_content(true)
                        .child(Label::new(diag).size(LabelSize::Small)),
                )
            })
            .when(!bench.port_conflicts.is_empty(), |header| {
                header.child(
                    Banner::new()
                        .severity(Severity::Warning)
                        .wrap_content(true)
                        .child(
                            Label::new(format!(
                                "{} port conflict(s) detected on this bench.",
                                bench.port_conflicts.len()
                            ))
                            .size(LabelSize::Small),
                        )
                        .action_slot(
                            Button::new("header-inspect-ports", "Inspect Ports")
                                .style(ButtonStyle::Outlined)
                                .size(ButtonSize::Compact)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_active_tab(DashboardTab::Config, cx);
                                })),
                        ),
                )
            })
    }

    fn render_sites_tab(&self, bench: &BenchInfo, cx: &mut Context<Self>) -> impl IntoElement {
        let effective_port = bench.ports.map(|ports| ports.webserver_port).unwrap_or(8000);
        let is_default_port = bench.ports.is_none();

        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        Label::new(format!(
                            "Serving on :{effective_port} · Click a site URL to open in browser"
                        ))
                        .size(LabelSize::XSmall)
                        .color(Color::Muted),
                    )
                    .child(
                        Button::new("sites-new", "New Site")
                            .style(ButtonStyle::Tinted(TintColor::Accent))
                            .size(ButtonSize::Compact)
                            .start_icon(Icon::new(IconName::Plus).size(IconSize::XSmall))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_drawer(ActiveDrawer::NewSite, window, cx);
                            })),
                    ),
            )
            .child(if bench.sites.is_empty() {
                v_flex()
                    .w_full()
                    .min_w_0()
                    .p_6()
                    .gap_2()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().colors().border_variant)
                    .bg(cx.theme().colors().surface_background)
                    .child(
                        Label::new("No sites in this bench").weight(gpui::FontWeight::SEMIBOLD),
                    )
                    .child(
                        div().w_full().min_w_0().child(
                            Label::new(if is_default_port {
                                "Create a local site (such as site1.localhost). No webserver port is configured yet, so it will default to :8000.".to_string()
                            } else {
                                format!("Create a local site (such as site1.localhost) to serve it on port {effective_port}.")
                            })
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                        ),
                    )
                    .child(
                        h_flex().child(
                            Button::new("sites-empty-create", "Create Site")
                                .style(ButtonStyle::Tinted(TintColor::Accent))
                                .start_icon(Icon::new(IconName::Plus).size(IconSize::Small))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_drawer(ActiveDrawer::NewSite, window, cx);
                                })),
                        ),
                    )
            } else {
                let mut rows = Vec::with_capacity(bench.sites.len());
                for site in &bench.sites {
                    rows.push(self.render_site_row(bench, site, cx));
                }
                v_flex()
                    .w_full()
                    .min_w_0()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().colors().border_variant)
                    .bg(cx.theme().colors().surface_background)
                    .overflow_hidden()
                    .children(rows)
            })
    }

    fn render_site_row(
        &self,
        bench: &BenchInfo,
        site: &SiteInfo,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let port = bench.ports.map(|ports| ports.webserver_port).unwrap_or(8000);
        let url = site_browser_url(&site.name, bench.ports);
        let url_link = url.clone();
        let is_busy = self.store.read(cx).is_busy;
        let bench_for_apps = bench.realpath.clone();
        let site_for_apps = site.name.clone();
        let bench_for_console = bench.clone();
        let site_for_console = site.name.clone();
        let bench_for_migrate = bench.realpath.clone();
        let site_for_migrate = site.name.clone();
        let bench_for_cache = bench.realpath.clone();
        let site_for_cache = site.name.clone();
        let bench_for_menu = bench.realpath.clone();
        let site_for_menu = site.name.clone();
        let developer_mode = site.developer_mode;
        let store_for_menu = self.store.clone();
        let view_for_menu = cx.weak_entity();
        let compact = self.density == UiDensity::Compact;

        let refresh_apps_btn = IconButton::new(
            SharedString::from(format!("site-refresh-apps-{}", site.name)),
            IconName::RotateCw,
        )
        .icon_size(IconSize::XSmall)
        .disabled(site.apps_status == SiteAppsStatus::Loading)
        .tooltip(Tooltip::text("Refresh installed apps list"))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.store.update(cx, |store, cx| {
                store.load_site_apps(bench_for_apps.clone(), site_for_apps.clone(), cx);
            });
        }));

        let apps_view = match site.apps_status {
            SiteAppsStatus::Idle => h_flex()
                .items_center()
                .gap_1()
                .child(
                    Label::new("Apps not queried yet")
                        .size(LabelSize::XSmall)
                        .color(Color::Muted),
                )
                .child(refresh_apps_btn)
                .into_any_element(),
            SiteAppsStatus::Loading => h_flex()
                .items_center()
                .gap_1()
                .child(
                    Icon::new(IconName::LoadCircle)
                        .size(IconSize::XSmall)
                        .color(Color::Muted)
                        .with_rotate_animation(2),
                )
                .child(
                    Label::new("Loading installed apps…")
                        .size(LabelSize::XSmall)
                        .color(Color::Muted),
                )
                .into_any_element(),
            SiteAppsStatus::DbOffline => h_flex()
                .items_center()
                .gap_1()
                .child(
                    Icon::new(IconName::Warning)
                        .size(IconSize::XSmall)
                        .color(Color::Warning),
                )
                .child(
                    Label::new("MariaDB offline")
                        .size(LabelSize::XSmall)
                        .color(Color::Warning),
                )
                .child(refresh_apps_btn)
                .into_any_element(),
            SiteAppsStatus::Ok => {
                let apps = site.installed_apps.as_deref().unwrap_or(&[]);
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(
                        Label::new(format!("Installed ({}):", apps.len()))
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    )
                    .children(
                        apps.iter()
                            .map(|name| mono_pill(name.clone(), Color::Default, cx)),
                    )
                    .child(refresh_apps_btn)
                    .into_any_element()
            }
        };

        let mode_badge = if site.developer_mode {
            mono_pill("developer_mode", Color::Accent, cx)
        } else {
            div()
                .id(SharedString::from(format!("site-mode-badge-{}", site.name)))
                .tooltip(Tooltip::text(
                    "developer_mode is off. Enable it via the ⋯ menu for local development.",
                ))
                .child(pill("production", Color::Warning, cx))
                .into_any_element()
        };

        let more_menu = PopoverMenu::new(SharedString::from(format!(
            "site-more-menu-{}",
            site.name
        )))
        .anchor(Anchor::TopRight)
        .trigger_with_tooltip(
            IconButton::new(
                SharedString::from(format!("site-more-btn-{}", site.name)),
                IconName::Ellipsis,
            )
            .icon_size(IconSize::XSmall)
            .style(ButtonStyle::Outlined),
            Tooltip::text("More site actions"),
        )
        .menu(move |window, cx| {
            let bench_path = bench_for_menu.clone();
            let site_name = site_for_menu.clone();
            let store = store_for_menu.clone();
            let view = view_for_menu.clone();
            Some(ContextMenu::build(window, cx, move |mut menu, _, _| {
                let bench_backup = bench_path.clone();
                let site_backup = site_name.clone();
                let store_backup = store.clone();
                let view_backup = view.clone();
                menu = menu.item(
                    ContextMenuEntry::new("Backup (with files)")
                        .icon(IconName::Download)
                        .icon_position(IconPosition::Start)
                        .disabled(is_busy)
                        .handler(move |_, cx| {
                            view_backup
                                .update(cx, |this, cx| {
                                    this.set_active_tab(DashboardTab::Activity, cx);
                                })
                                .log_err();
                            store_backup.update(cx, |store, cx| {
                                store.backup_site_action(
                                    bench_backup.clone(),
                                    BackupSiteInput {
                                        site_name: site_backup.clone(),
                                        with_files: true,
                                    },
                                    cx,
                                );
                            });
                        }),
                );

                let site_restore = site_name.clone();
                let view_restore = view.clone();
                menu = menu.item(
                    ContextMenuEntry::new("Restore from Backup…")
                        .icon(IconName::FolderOpen)
                        .icon_position(IconPosition::Start)
                        .disabled(is_busy)
                        .handler(move |window, cx| {
                            view_restore
                                .update(cx, |this, cx| {
                                    this.open_drawer(
                                        ActiveDrawer::RestoreSite {
                                            site_name: site_restore.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                })
                                .log_err();
                        }),
                );

                if !developer_mode {
                    let bench_dev = bench_path.clone();
                    let site_dev = site_name.clone();
                    let store_dev = store.clone();
                    let view_dev = view.clone();
                    menu = menu.item(
                        ContextMenuEntry::new("Enable developer_mode")
                            .icon(IconName::Settings)
                            .icon_position(IconPosition::Start)
                            .disabled(is_busy)
                            .handler(move |_, cx| {
                                view_dev
                                    .update(cx, |this, cx| {
                                        this.set_active_tab(DashboardTab::Activity, cx);
                                    })
                                    .log_err();
                                store_dev.update(cx, |store, cx| {
                                    store.enable_developer_mode_action(
                                        bench_dev.clone(),
                                        site_dev.clone(),
                                        cx,
                                    );
                                });
                            }),
                    );
                }

                let site_drop = site_name.clone();
                let view_drop = view.clone();
                menu = menu.separator().item(
                    ContextMenuEntry::new("Drop Site…")
                        .icon(IconName::Trash)
                        .icon_position(IconPosition::Start)
                        .icon_color(Color::Error)
                        .disabled(is_busy)
                        .handler(move |window, cx| {
                            view_drop
                                .update(cx, |this, cx| {
                                    this.open_drawer(
                                        ActiveDrawer::DropSite {
                                            site_name: site_drop.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                })
                                .log_err();
                        }),
                );
                menu
            }))
        });

        v_flex()
            .w_full()
            .min_w_0()
            .px_3()
            .py(if compact { px(8.) } else { px(12.) })
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().colors().border_variant)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .id(SharedString::from(format!("site-link-{}", site.name)))
                            .gap_1()
                            .cursor_pointer()
                            .tooltip(Tooltip::text(format!("Open {url} in browser")))
                            .on_click(move |_, _, cx| {
                                cx.open_url(&url_link);
                            })
                            .child(
                                Icon::new(IconName::ToolWeb)
                                    .size(IconSize::XSmall)
                                    .color(Color::Accent),
                            )
                            .child(
                                Label::new(format!("{}:{port}", site.name))
                                    .size(LabelSize::Small)
                                    .color(Color::Accent)
                                    .buffer_font(cx)
                                    .weight(gpui::FontWeight::MEDIUM),
                            )
                            .child(
                                Icon::new(IconName::ArrowUpRight)
                                    .size(IconSize::XSmall)
                                    .color(Color::Accent),
                            ),
                    )
                    .child(mode_badge),
            )
            .child(div().w_full().min_w_0().child(apps_view))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new(
                            SharedString::from(format!("site-migrate-{}", site.name)),
                            "Migrate",
                        )
                        .style(ButtonStyle::Outlined)
                        .size(ButtonSize::Compact)
                        .disabled(is_busy)
                        .start_icon(Icon::new(IconName::RotateCw).size(IconSize::XSmall))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.active_tab = DashboardTab::Activity;
                            this.store.update(cx, |store, cx| {
                                store.migrate_site_action(
                                    bench_for_migrate.clone(),
                                    site_for_migrate.clone(),
                                    cx,
                                );
                            });
                        })),
                    )
                    .child(
                        Button::new(
                            SharedString::from(format!("site-cache-{}", site.name)),
                            "Clear Cache",
                        )
                        .style(ButtonStyle::Outlined)
                        .size(ButtonSize::Compact)
                        .disabled(is_busy)
                        .start_icon(Icon::new(IconName::Eraser).size(IconSize::XSmall))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.active_tab = DashboardTab::Activity;
                            this.store.update(cx, |store, cx| {
                                store.clear_site_cache_action(
                                    bench_for_cache.clone(),
                                    site_for_cache.clone(),
                                    cx,
                                );
                            });
                        })),
                    )
                    .child(
                        Button::new(
                            SharedString::from(format!("site-console-{}", site.name)),
                            "Console",
                        )
                        .style(ButtonStyle::Outlined)
                        .size(ButtonSize::Compact)
                        .start_icon(Icon::new(IconName::Terminal).size(IconSize::XSmall))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let workspace = this.workspace.clone();
                            this.store.update(cx, |store, cx| {
                                store.open_site_console_terminal(
                                    &bench_for_console,
                                    &site_for_console,
                                    &workspace,
                                    window,
                                    cx,
                                );
                            });
                        })),
                    )
                    .child(div().ml_auto().child(more_menu)),
            )
            .into_any_element()
    }

    fn render_apps_tab(&self, bench: &BenchInfo, cx: &mut Context<Self>) -> impl IntoElement {
        let has_custom_apps = bench.apps.iter().any(|app| app.name != "frappe");
        let mut rows = Vec::with_capacity(bench.apps.len());
        for app in &bench.apps {
            rows.push(self.render_app_row(bench, app, cx));
        }

        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        Label::new("Apps installed in this bench directory")
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .child(
                                Button::new("apps-get", "Get App")
                                    .style(ButtonStyle::Outlined)
                                    .size(ButtonSize::Compact)
                                    .start_icon(
                                        Icon::new(IconName::Download).size(IconSize::XSmall),
                                    )
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_drawer(ActiveDrawer::GetApp, window, cx);
                                    })),
                            )
                            .child(
                                Button::new("apps-create", "Create App")
                                    .style(ButtonStyle::Tinted(TintColor::Accent))
                                    .size(ButtonSize::Compact)
                                    .start_icon(Icon::new(IconName::Plus).size(IconSize::XSmall))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_drawer(ActiveDrawer::CreateApp, window, cx);
                                    })),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().colors().border_variant)
                    .bg(cx.theme().colors().surface_background)
                    .overflow_hidden()
                    .children(rows),
            )
            .when(!has_custom_apps, |section| {
                section.child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .p_4()
                        .gap_1p5()
                        .rounded_md()
                        .border_1()
                        .border_color(cx.theme().colors().border_variant)
                        .bg(cx.theme().colors().surface_background)
                        .child(
                            Label::new("No custom apps installed")
                                .weight(gpui::FontWeight::SEMIBOLD),
                        )
                        .child(
                            div().w_full().min_w_0().child(
                                Label::new("Only the core frappe framework is in this bench. Scaffold a custom app or install one from a Git repository.")
                                    .size(LabelSize::Small)
                                    .color(Color::Muted),
                            ),
                        ),
                )
            })
    }

    fn render_app_row(
        &self,
        bench: &BenchInfo,
        app: &AppInfo,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let app_folder = app.path.clone();
        let app_name = app.name.clone();
        let bench_path = bench.realpath.clone();
        let is_core = app.name == "frappe";
        let is_busy = self.store.read(cx).is_busy;
        let unverified_sites = bench
            .sites
            .iter()
            .filter(|site| site.apps_status != SiteAppsStatus::Ok)
            .count();
        let has_offline = bench
            .sites
            .iter()
            .any(|site| site.apps_status == SiteAppsStatus::DbOffline);
        let blocking_sites: Vec<String> = bench
            .sites
            .iter()
            .filter(|site| {
                site.installed_apps
                    .as_ref()
                    .is_some_and(|apps| apps.iter().any(|name| name == &app.name))
            })
            .map(|site| site.name.clone())
            .collect();
        let remove_disabled =
            is_core || is_busy || !blocking_sites.is_empty() || unverified_sites > 0;
        let blocking_note = if is_core {
            None
        } else if !blocking_sites.is_empty() {
            Some(format!(
                "Uninstall from {} before removing app",
                blocking_sites.join(", ")
            ))
        } else if has_offline {
            Some("MariaDB offline — cannot verify installed sites".to_string())
        } else if unverified_sites > 0 {
            Some("Checking sites…".to_string())
        } else {
            None
        };
        let compact = self.density == UiDensity::Compact;

        let site_action_element: Option<gpui::AnyElement> =
            if !is_core && bench.sites.len() == 1 {
                let site = &bench.sites[0];
                let is_installed = site
                    .installed_apps
                    .as_ref()
                    .is_some_and(|apps| apps.iter().any(|name| name == &app.name));
                let site_name = site.name.clone();
                let bench_site_op = bench.realpath.clone();
                let app_site_op = app.name.clone();
                Some(
                    Button::new(
                        SharedString::from(format!("app-site-{}-{}", app.name, site.name)),
                        if is_installed {
                            format!("Uninstall from {}", site.name)
                        } else {
                            format!("Install on {}", site.name)
                        },
                    )
                    .style(ButtonStyle::Outlined)
                    .size(ButtonSize::Compact)
                    .disabled(is_busy)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.active_tab = DashboardTab::Activity;
                        this.store.update(cx, |store, cx| {
                            if is_installed {
                                store.uninstall_app_action(
                                    bench_site_op.clone(),
                                    site_name.clone(),
                                    app_site_op.clone(),
                                    cx,
                                );
                            } else {
                                store.install_app_action(
                                    bench_site_op.clone(),
                                    site_name.clone(),
                                    app_site_op.clone(),
                                    cx,
                                );
                            }
                        });
                    }))
                    .into_any_element(),
                )
            } else if !is_core && bench.sites.len() > 1 {
                let sites_state: Vec<(String, bool)> = bench
                    .sites
                    .iter()
                    .map(|site| {
                        let installed = site
                            .installed_apps
                            .as_ref()
                            .is_some_and(|apps| apps.iter().any(|name| name == &app.name));
                        (site.name.clone(), installed)
                    })
                    .collect();
                let installed_count = sites_state.iter().filter(|(_, inst)| *inst).count();
                let total_sites = sites_state.len();
                let bench_menu = bench.realpath.clone();
                let app_menu = app.name.clone();
                let store_menu = self.store.clone();
                let view_menu = cx.weak_entity();
                Some(
                    PopoverMenu::new(SharedString::from(format!(
                        "app-manage-sites-menu-{}",
                        app.name
                    )))
                    .anchor(Anchor::TopLeft)
                    .trigger_with_tooltip(
                        Button::new(
                            SharedString::from(format!("app-manage-sites-btn-{}", app.name)),
                            format!("Manage Sites ({installed_count}/{total_sites})"),
                        )
                        .style(ButtonStyle::Outlined)
                        .size(ButtonSize::Compact)
                        .end_icon(Icon::new(IconName::ChevronDown).size(IconSize::XSmall)),
                        Tooltip::text("Install or uninstall this app on bench sites"),
                    )
                    .menu(move |window, cx| {
                        let sites = sites_state.clone();
                        let bench_path = bench_menu.clone();
                        let app_name = app_menu.clone();
                        let store = store_menu.clone();
                        let view = view_menu.clone();
                        Some(ContextMenu::build(window, cx, move |mut menu, _, _| {
                            menu = menu.header("Install / Uninstall on Sites");
                            for (site_name, is_installed) in sites {
                                let bench_op = bench_path.clone();
                                let app_op = app_name.clone();
                                let site_op = site_name.clone();
                                let store_op = store.clone();
                                let view_op = view.clone();
                                menu = menu.toggleable_entry_disabled_when(
                                    site_name,
                                    is_installed,
                                    is_busy,
                                    IconPosition::Start,
                                    None,
                                    move |_, cx| {
                                        view_op
                                            .update(cx, |this, cx| {
                                                this.set_active_tab(DashboardTab::Activity, cx);
                                            })
                                            .log_err();
                                        store_op.update(cx, |store, cx| {
                                            if is_installed {
                                                store.uninstall_app_action(
                                                    bench_op.clone(),
                                                    site_op.clone(),
                                                    app_op.clone(),
                                                    cx,
                                                );
                                            } else {
                                                store.install_app_action(
                                                    bench_op.clone(),
                                                    site_op.clone(),
                                                    app_op.clone(),
                                                    cx,
                                                );
                                            }
                                        });
                                    },
                                );
                            }
                            menu
                        }))
                    })
                    .into_any_element(),
                )
            } else {
                None
            };

        v_flex()
            .w_full()
            .min_w_0()
            .px_3()
            .py(if compact { px(8.) } else { px(12.) })
            .gap_1p5()
            .border_b_1()
            .border_color(cx.theme().colors().border_variant)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .justify_between()
                    .items_center()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .child(
                                Icon::new(IconName::Box)
                                    .size(IconSize::XSmall)
                                    .color(if is_core { Color::Accent } else { Color::Muted }),
                            )
                            .child(
                                Label::new(app.name.clone())
                                    .size(LabelSize::Small)
                                    .buffer_font(cx)
                                    .weight(gpui::FontWeight::SEMIBOLD),
                            )
                            .when(is_core, |row| row.child(pill("Core", Color::Accent, cx)))
                            .when_some(app.branch.clone(), |row, branch| {
                                row.child(mono_pill(branch, Color::Muted, cx))
                            })
                            .when_some(app.version.clone(), |row, version| {
                                row.child(mono_pill(format!("v{version}"), Color::Muted, cx))
                            }),
                    )
                    .child(if !blocking_sites.is_empty() {
                        h_flex()
                            .flex_wrap()
                            .gap_1()
                            .children(
                                blocking_sites
                                    .iter()
                                    .map(|site| mono_pill(site.clone(), Color::Default, cx)),
                            )
                            .into_any_element()
                    } else if has_offline {
                        Label::new("MariaDB offline")
                            .size(LabelSize::XSmall)
                            .color(Color::Warning)
                            .into_any_element()
                    } else if unverified_sites > 0 {
                        Label::new("Checking sites…")
                            .size(LabelSize::XSmall)
                            .color(Color::Muted)
                            .into_any_element()
                    } else {
                        Label::new("Not installed on any site")
                            .size(LabelSize::XSmall)
                            .color(Color::Muted)
                            .into_any_element()
                    }),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(
                        Button::new(
                            SharedString::from(format!("app-open-{}", app.name)),
                            "Open Folder",
                        )
                        .style(ButtonStyle::Outlined)
                        .size(ButtonSize::Compact)
                        .start_icon(Icon::new(IconName::FolderOpen).size(IconSize::XSmall))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.workspace
                                .update(cx, |workspace, cx| {
                                    workspace
                                        .open_paths(
                                            vec![app_folder.clone()],
                                            OpenOptions {
                                                add_dirs_to_sidebar: false,
                                                ..OpenOptions::default()
                                            },
                                            None,
                                            window,
                                            cx,
                                        )
                                        .detach();
                                })
                                .log_err();
                        })),
                    )
                    .when_some(site_action_element, |row, el| row.child(el))
                    .when(!is_core, |row| {
                        let bench_remove = bench_path.clone();
                        let app_remove = app_name.clone();
                        row.child(
                            div().ml_auto().child(
                                Button::new(
                                    SharedString::from(format!("app-remove-{}", app.name)),
                                    "Remove App",
                                )
                                .style(ButtonStyle::Subtle)
                                .size(ButtonSize::Compact)
                                .color(Color::Error)
                                .start_icon(
                                    Icon::new(IconName::Trash)
                                        .size(IconSize::XSmall)
                                        .color(if remove_disabled {
                                            Color::Muted
                                        } else {
                                            Color::Error
                                        }),
                                )
                                .disabled(remove_disabled)
                                .tooltip(Tooltip::text(
                                    blocking_note
                                        .clone()
                                        .unwrap_or_else(|| "Remove app from bench".to_string()),
                                ))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.active_tab = DashboardTab::Activity;
                                    this.store.update(cx, |store, cx| {
                                        store.remove_app_action(
                                            bench_remove.clone(),
                                            app_remove.clone(),
                                            cx,
                                        );
                                    });
                                })),
                            ),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_config_tab(&self, bench: &BenchInfo, cx: &mut Context<Self>) -> impl IntoElement {
        let is_busy = self.store.read(cx).is_busy;
        let is_pilot = bench.manager == BenchManager::Pilot;
        let bench_for_reassign = bench.realpath.clone();
        let bench_for_node_save = bench.realpath.clone();
        let bench_for_node_auto = bench.realpath.clone();
        let bench_for_debugger = bench.realpath.clone();
        let current_override = bench.node_version_override.clone();
        let bench_toml_path = bench.path.join("bench.toml");
        let common_config_path = bench.path.join("sites/common_site_config.json");
        let procfile_path = bench.path.join("Procfile");

        v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .when(!bench.port_conflicts.is_empty(), |section| {
                section.child(
                    Banner::new()
                        .severity(Severity::Warning)
                        .wrap_content(true)
                        .child(
                            v_flex()
                                .gap_1()
                                .child(
                                    Label::new("Port conflict detected")
                                        .size(LabelSize::Small)
                                        .weight(gpui::FontWeight::SEMIBOLD),
                                )
                                .children(bench.port_conflicts.iter().map(|conflict| {
                                    Label::new(format!("• {conflict}")).size(LabelSize::XSmall)
                                })),
                        ),
                )
            })
            .child(
                h_flex().w_full().flex_wrap().gap_2().children([
                    config_stat_card(
                        "Webserver",
                        bench
                            .ports
                            .map(|ports| format!(":{}", ports.webserver_port))
                            .unwrap_or_else(|| "Not set".to_string()),
                        cx,
                    ),
                    config_stat_card(
                        "SocketIO",
                        bench
                            .ports
                            .map(|ports| format!(":{}", ports.socketio_port))
                            .unwrap_or_else(|| "Not set".to_string()),
                        cx,
                    ),
                    config_stat_card(
                        "Redis Cache",
                        bench
                            .ports
                            .map(|ports| format!(":{}", ports.redis_cache_port))
                            .unwrap_or_else(|| "Not set".to_string()),
                        cx,
                    ),
                    config_stat_card(
                        "Redis Queue",
                        bench
                            .ports
                            .map(|ports| format!(":{}", ports.redis_queue_port))
                            .unwrap_or_else(|| "Not set".to_string()),
                        cx,
                    ),
                    config_stat_card(
                        "DNS Multitenant",
                        if bench.dns_multitenant {
                            "Enabled".to_string()
                        } else {
                            "Disabled".to_string()
                        },
                        cx,
                    ),
                ]),
            )
            .child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .p_3()
                    .gap_3()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().colors().border_variant)
                    .bg(cx.theme().colors().surface_background)
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .flex_wrap()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w(px(220.))
                                    .gap_0p5()
                                    .child(
                                        Label::new(if is_pilot {
                                            "Pilot Configuration (`bench.toml`)"
                                        } else {
                                            "Bench Configuration & Ports"
                                        })
                                        .weight(gpui::FontWeight::SEMIBOLD),
                                    )
                                    .child(
                                        div().w_full().min_w_0().child(
                                            Label::new(if is_pilot {
                                                "Pilot manages ports, workers, and services in `bench.toml`."
                                            } else {
                                                "Writes timestamped .bak backups of common_site_config.json and Procfile before assigning a free 4-port block."
                                            })
                                            .size(LabelSize::Small)
                                            .color(Color::Muted),
                                        ),
                                    ),
                            )
                            .child(
                                h_flex()
                                    .flex_shrink_0()
                                    .flex_wrap()
                                    .gap_1p5()
                                    .when(is_pilot, |row| {
                                        let toml_path = bench_toml_path.clone();
                                        row.child(
                                            Button::new("config-open-bench-toml", "Open bench.toml")
                                                .style(ButtonStyle::Outlined)
                                                .size(ButtonSize::Compact)
                                                .start_icon(
                                                    Icon::new(IconName::FolderOpen)
                                                        .size(IconSize::XSmall),
                                                )
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.workspace
                                                        .update(cx, |workspace, cx| {
                                                            workspace
                                                                .open_paths(
                                                                    vec![toml_path.clone()],
                                                                    OpenOptions::default(),
                                                                    None,
                                                                    window,
                                                                    cx,
                                                                )
                                                                .detach();
                                                        })
                                                        .log_err();
                                                })),
                                        )
                                    })
                                    .when(!is_pilot, |row| {
                                        let cfg_path = common_config_path.clone();
                                        let proc_path = procfile_path.clone();
                                        row.child(
                                            Button::new(
                                                "config-open-common-json",
                                                "common_site_config.json",
                                            )
                                            .style(ButtonStyle::Outlined)
                                            .size(ButtonSize::Compact)
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                this.workspace
                                                    .update(cx, |workspace, cx| {
                                                        workspace
                                                            .open_paths(
                                                                vec![cfg_path.clone()],
                                                                OpenOptions::default(),
                                                                None,
                                                                window,
                                                                cx,
                                                            )
                                                            .detach();
                                                    })
                                                    .log_err();
                                            })),
                                        )
                                        .child(
                                            Button::new("config-open-procfile", "Procfile")
                                                .style(ButtonStyle::Outlined)
                                                .size(ButtonSize::Compact)
                                                .on_click(cx.listener(move |this, _, window, cx| {
                                                    this.workspace
                                                        .update(cx, |workspace, cx| {
                                                            workspace
                                                                .open_paths(
                                                                    vec![proc_path.clone()],
                                                                    OpenOptions::default(),
                                                                    None,
                                                                    window,
                                                                    cx,
                                                                )
                                                                .detach();
                                                        })
                                                        .log_err();
                                                })),
                                        )
                                        .child(
                                            Button::new("config-reassign-ports", "Reassign Ports")
                                                .style(ButtonStyle::Outlined)
                                                .size(ButtonSize::Compact)
                                                .disabled(bench.status.is_running() || is_busy)
                                                .tooltip(Tooltip::text(if bench.status.is_running() {
                                                    "Stop the bench before reassigning ports"
                                                } else {
                                                    "Assign a free 4-port block to this bench"
                                                }))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.active_tab = DashboardTab::Activity;
                                                    this.store.update(cx, |store, cx| {
                                                        store.reassign_ports_action(
                                                            bench_for_reassign.clone(),
                                                            cx,
                                                        );
                                                    });
                                                })),
                                        )
                                    }),
                            ),
                    )
                    .child(Divider::horizontal())
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .gap_2()
                            .child(
                                Label::new("Node Version Override")
                                    .weight(gpui::FontWeight::SEMIBOLD),
                            )
                            .child(
                                div().w_full().min_w_0().child(
                                    Label::new(format!(
                                        "Active binary: {}",
                                        bench
                                            .node_path
                                            .as_ref()
                                            .map(|path| path.display().to_string())
                                            .unwrap_or_else(|| "System PATH default".to_string())
                                    ))
                                    .size(LabelSize::XSmall)
                                    .buffer_font(cx)
                                    .color(Color::Muted),
                                ),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .flex_wrap()
                                    .gap_1()
                                    .child(
                                        Button::new(
                                            "node-preset-auto",
                                            "Auto (Procfile / System)",
                                        )
                                        .style(if current_override.is_none() {
                                            ButtonStyle::Tinted(TintColor::Accent)
                                        } else {
                                            ButtonStyle::Outlined
                                        })
                                        .size(ButtonSize::Compact)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.store.update(cx, |store, cx| {
                                                store.set_node_override(
                                                    bench_for_node_auto.clone(),
                                                    None,
                                                    cx,
                                                );
                                            });
                                        })),
                                    )
                                    .children(NODE_VERSION_PRESETS.iter().map(|version| {
                                        let is_active =
                                            current_override.as_deref() == Some(*version);
                                        let bench_path = bench.realpath.clone();
                                        let version_owned = (*version).to_string();
                                        Button::new(
                                            SharedString::from(format!("node-preset-{version}")),
                                            format!("Node {version}"),
                                        )
                                        .style(if is_active {
                                            ButtonStyle::Tinted(TintColor::Accent)
                                        } else {
                                            ButtonStyle::Outlined
                                        })
                                        .size(ButtonSize::Compact)
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.store.update(cx, |store, cx| {
                                                store.set_node_override(
                                                    bench_path.clone(),
                                                    Some(version_owned.clone()),
                                                    cx,
                                                );
                                            });
                                        }))
                                    })),
                            )
                            .child(
                                h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(200.))
                                            .child(self.inputs.node_override.clone()),
                                    )
                                    .child(
                                        div().flex_shrink_0().child(
                                            Button::new("save-node-override", "Apply Custom")
                                                .style(ButtonStyle::Outlined)
                                                .size(ButtonSize::Compact)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let value = non_empty(
                                                        this.inputs
                                                            .node_override
                                                            .read(cx)
                                                            .text(cx),
                                                    );
                                                    this.store.update(cx, |store, cx| {
                                                        store.set_node_override(
                                                            bench_for_node_save.clone(),
                                                            value,
                                                            cx,
                                                        );
                                                    });
                                                })),
                                        ),
                                    ),
                            ),
                    )
                    .child(Divider::horizontal())
                    .child(
                        h_flex()
                            .w_full()
                            .min_w_0()
                            .flex_wrap()
                            .justify_between()
                            .items_center()
                            .gap_2()
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w(px(220.))
                                    .gap_0p5()
                                    .child(
                                        Label::new("Python Debugger (.zed/debug.json)")
                                            .weight(gpui::FontWeight::SEMIBOLD),
                                    )
                                    .child(
                                        div().w_full().min_w_0().child(
                                            Label::new("Generates a Benchpress Debugpy launch profile targeting this bench's env/bin/python and webserver_port.")
                                                .size(LabelSize::Small)
                                                .color(Color::Muted),
                                        ),
                                    ),
                            )
                            .child(
                                div().flex_shrink_0().child(
                                    Button::new("config-generate-debug", "Setup Debugger")
                                        .style(ButtonStyle::Tinted(TintColor::Accent))
                                        .size(ButtonSize::Compact)
                                        .disabled(is_busy)
                                        .start_icon(
                                            Icon::new(IconName::Debug).size(IconSize::XSmall),
                                        )
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.store.update(cx, |store, cx| {
                                                store.setup_debugger_action(
                                                    bench_for_debugger.clone(),
                                                    cx,
                                                );
                                            });
                                        })),
                                ),
                            ),
                    ),
            )
    }

    fn render_activity_tab(&self, bench: &BenchInfo, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let all_operations = store.operations.clone();
        let is_busy = store.is_busy;
        let only_current = self.activity_only_current_bench;
        let bench_name = bench.name.clone();
        let bench_ops_count = all_operations
            .iter()
            .filter(|entry| entry.bench_name.as_deref() == Some(bench_name.as_str()))
            .count();
        let visible_operations: Vec<ActivityEntry> = if only_current {
            all_operations
                .iter()
                .filter(|entry| entry.bench_name.as_deref() == Some(bench_name.as_str()))
                .cloned()
                .collect()
        } else {
            all_operations.clone()
        };
        let bench_for_migrate = bench.realpath.clone();
        let bench_for_build = bench.realpath.clone();
        let bench_for_cache = bench.realpath.clone();

        v_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new(
                                    "activity-scope-all",
                                    format!("All benches ({})", all_operations.len()),
                                )
                                .style(if !only_current {
                                    ButtonStyle::Tinted(TintColor::Accent)
                                } else {
                                    ButtonStyle::Outlined
                                })
                                .size(ButtonSize::Compact)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.activity_only_current_bench = false;
                                    cx.notify();
                                })),
                            )
                            .child(
                                Button::new(
                                    "activity-scope-bench",
                                    format!("Only {bench_name} ({bench_ops_count})"),
                                )
                                .style(if only_current {
                                    ButtonStyle::Tinted(TintColor::Accent)
                                } else {
                                    ButtonStyle::Outlined
                                })
                                .size(ButtonSize::Compact)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.activity_only_current_bench = true;
                                    cx.notify();
                                })),
                            ),
                    )
                    .when(!all_operations.is_empty(), |row| {
                        row.child(
                            Button::new("activity-clear", "Clear All")
                                .style(ButtonStyle::Subtle)
                                .size(ButtonSize::Compact)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.collapsed_operations.clear();
                                    this.store.update(cx, |store, cx| store.clear_operations(cx));
                                })),
                        )
                    }),
            )
            .child(if visible_operations.is_empty() {
                v_flex()
                    .w_full()
                    .min_w_0()
                    .p_6()
                    .gap_2()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().colors().border_variant)
                    .bg(cx.theme().colors().surface_background)
                    .child(
                        Label::new(if only_current && !all_operations.is_empty() {
                            format!("No activity recorded for `{bench_name}` yet")
                        } else {
                            "No activity recorded yet".to_string()
                        })
                        .weight(gpui::FontWeight::SEMIBOLD),
                    )
                    .child(
                        div().w_full().min_w_0().child(
                            Label::new("Live streaming logs for migrations, asset builds, cache clears, backups, and app commands appear here.")
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        ),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .flex_wrap()
                            .gap_1p5()
                            .child(
                                Button::new("act-quick-migrate", "Migrate All")
                                    .style(ButtonStyle::Outlined)
                                    .size(ButtonSize::Compact)
                                    .disabled(is_busy)
                                    .start_icon(
                                        Icon::new(IconName::RotateCw).size(IconSize::XSmall),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |store, cx| {
                                            store.run_bench_cli_action(
                                                bench_for_migrate.clone(),
                                                "Migrate all sites",
                                                vec![
                                                    "--site".into(),
                                                    "all".into(),
                                                    "migrate".into(),
                                                ],
                                                cx,
                                            );
                                        });
                                    })),
                            )
                            .child(
                                Button::new("act-quick-build", "Build Assets")
                                    .style(ButtonStyle::Outlined)
                                    .size(ButtonSize::Compact)
                                    .disabled(is_busy)
                                    .start_icon(
                                        Icon::new(IconName::ToolHammer).size(IconSize::XSmall),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |store, cx| {
                                            store.build_assets_action(bench_for_build.clone(), cx);
                                        });
                                    })),
                            )
                            .child(
                                Button::new("act-quick-cache", "Clear Cache")
                                    .style(ButtonStyle::Outlined)
                                    .size(ButtonSize::Compact)
                                    .disabled(is_busy)
                                    .start_icon(Icon::new(IconName::Eraser).size(IconSize::XSmall))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |store, cx| {
                                            store.run_bench_cli_action(
                                                bench_for_cache.clone(),
                                                "Clear cache",
                                                vec![
                                                    "--site".into(),
                                                    "all".into(),
                                                    "clear-cache".into(),
                                                ],
                                                cx,
                                            );
                                        });
                                    })),
                            ),
                    )
            } else {
                v_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .children(visible_operations.iter().map(|entry| {
                        self.render_operation_card(entry, cx)
                    }))
            })
    }

    fn render_operation_card(
        &self,
        entry: &ActivityEntry,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let status_color = match entry.status {
            ActivityStatus::Running => Color::Accent,
            ActivityStatus::Succeeded => Color::Success,
            ActivityStatus::Failed => Color::Error,
        };
        let is_running = entry.status == ActivityStatus::Running;
        let is_collapsed = self.collapsed_operations.contains(&entry.id);
        let toggle_id = entry.id.clone();
        let line_count = entry.output_lines.len();
        let full_output = if !entry.output_lines.is_empty() {
            Some(entry.output_lines.join("\n"))
        } else {
            entry.message.clone()
        };

        v_flex()
            .w_full()
            .min_w_0()
            .p_3()
            .gap_1p5()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().colors().border_variant)
            .bg(cx.theme().colors().surface_background)
            .child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .items_center()
                            .gap_1p5()
                            .when(is_running, |row| {
                                row.child(
                                    Icon::new(IconName::LoadCircle)
                                        .size(IconSize::XSmall)
                                        .color(Color::Accent)
                                        .with_rotate_animation(2),
                                )
                            })
                            .child(
                                Label::new(entry.operation.clone())
                                    .size(LabelSize::Small)
                                    .weight(gpui::FontWeight::SEMIBOLD),
                            )
                            .when_some(entry.bench_name.clone(), |row, name| {
                                row.child(mono_pill(name, Color::Muted, cx))
                            })
                            .child(pill(entry.status.label(), status_color, cx)),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap_1()
                            .when_some(full_output, |row, text| {
                                row.child(
                                    CopyButton::new(
                                        SharedString::from(format!("copy-op-{}", entry.id)),
                                        text,
                                    )
                                    .icon_size(IconSize::XSmall)
                                    .tooltip_label("Copy operation logs"),
                                )
                            })
                            .when(line_count > 0, |row| {
                                row.child(
                                    Button::new(
                                        SharedString::from(format!("toggle-op-{}", entry.id)),
                                        if is_collapsed {
                                            format!("Show {line_count} lines")
                                        } else {
                                            format!("Hide ({line_count})")
                                        },
                                    )
                                    .style(ButtonStyle::Subtle)
                                    .size(ButtonSize::Compact)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if !this.collapsed_operations.remove(&toggle_id) {
                                            this.collapsed_operations.insert(toggle_id.clone());
                                        }
                                        cx.notify();
                                    })),
                                )
                            })
                            .child(
                                Label::new(entry.updated_at.clone())
                                    .size(LabelSize::XSmall)
                                    .buffer_font(cx)
                                    .color(Color::Muted),
                            ),
                    ),
            )
            .when_some(entry.message.clone(), |card, message| {
                card.child(
                    div().w_full().min_w_0().child(
                        Label::new(message)
                            .size(LabelSize::XSmall)
                            .color(status_color),
                    ),
                )
            })
            .when(line_count > 0 && !is_collapsed, |card| {
                card.child(
                    div()
                        .id(SharedString::from(format!("op-log-scroll-{}", entry.id)))
                        .w_full()
                        .min_w_0()
                        .max_h(px(260.))
                        .overflow_y_scroll()
                        .overflow_x_hidden()
                        .p_2()
                        .rounded_sm()
                        .border_1()
                        .border_color(cx.theme().colors().border_variant)
                        .bg(cx.theme().colors().editor_background)
                        .child(
                            v_flex().w_full().min_w_0().gap_0p5().children(
                                entry.output_lines.iter().map(|line| {
                                    div().w_full().min_w_0().child(
                                        Label::new(line.clone())
                                            .size(LabelSize::XSmall)
                                            .buffer_font(cx)
                                            .color(Color::Default),
                                    )
                                }),
                            ),
                        ),
                )
            })
            .into_any_element()
    }
}

fn pill(text: impl Into<SharedString>, color: Color, cx: &App) -> gpui::AnyElement {
    div()
        .flex_shrink_0()
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .border_1()
        .border_color(cx.theme().colors().border_variant)
        .bg(cx.theme().colors().element_background)
        .child(Label::new(text).size(LabelSize::XSmall).color(color))
        .into_any_element()
}

fn mono_pill(text: impl Into<SharedString>, color: Color, cx: &App) -> gpui::AnyElement {
    div()
        .flex_shrink_0()
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .border_1()
        .border_color(cx.theme().colors().border_variant)
        .bg(cx.theme().colors().element_background)
        .child(
            Label::new(text)
                .size(LabelSize::XSmall)
                .buffer_font(cx)
                .color(color),
        )
        .into_any_element()
}

fn config_stat_card(label: &str, value: String, cx: &App) -> gpui::AnyElement {
    v_flex()
        .flex_1()
        .min_w(px(140.))
        .p_3()
        .gap_1()
        .rounded_md()
        .border_1()
        .border_color(cx.theme().colors().border_variant)
        .bg(cx.theme().colors().surface_background)
        .child(Label::new(label.to_string()).size(LabelSize::XSmall).color(Color::Muted))
        .child(
            Label::new(value)
                .size(LabelSize::Large)
                .buffer_font(cx)
                .weight(gpui::FontWeight::SEMIBOLD),
        )
        .into_any_element()
}

fn non_empty(value: String) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

impl EventEmitter<()> for FrappeStudioDashboard {}

impl Focusable for FrappeStudioDashboard {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Item for FrappeStudioDashboard {
    type Event = ();

    fn tab_content_text(&self, _detail: usize, _cx: &App) -> SharedString {
        "Frappe Studio".into()
    }
}

impl Render for FrappeStudioDashboard {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let selected_bench = store.selected_bench().cloned();
        let notice = store.notice.clone();
        let is_loading = store.is_loading;
        let is_busy = store.is_busy;
        let busy_label = store.busy_label.clone();
        let ops_count = store.operations.len();
        let has_running_op = store.has_running_operation();
        let last_op_failed = store.last_operation_failed();

        let tab_button = |id: &'static str,
                          label: String,
                          tab: DashboardTab,
                          badge: Option<gpui::AnyElement>,
                          cx: &mut Context<Self>| {
            let active = self.active_tab == tab;
            h_flex()
                .id(id)
                .items_center()
                .gap_1p5()
                .px_3()
                .py_1p5()
                .border_b_2()
                .border_color(if active {
                    cx.theme().colors().border_focused
                } else {
                    gpui::transparent_black()
                })
                .cursor_pointer()
                .when(!active, |el| {
                    el.hover(|style| style.bg(cx.theme().colors().element_hover))
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_active_tab(tab, cx);
                }))
                .child(
                    Label::new(label)
                        .size(LabelSize::Small)
                        .weight(if active {
                            gpui::FontWeight::SEMIBOLD
                        } else {
                            gpui::FontWeight::NORMAL
                        })
                        .color(if active { Color::Default } else { Color::Muted }),
                )
                .when_some(badge, |row, el| row.child(el))
        };

        let activity_badge: Option<gpui::AnyElement> = if has_running_op {
            Some(
                Icon::new(IconName::LoadCircle)
                    .size(IconSize::XSmall)
                    .color(Color::Accent)
                    .with_rotate_animation(2)
                    .into_any_element(),
            )
        } else if last_op_failed {
            Some(
                Icon::new(IconName::XCircle)
                    .size(IconSize::XSmall)
                    .color(Color::Error)
                    .into_any_element(),
            )
        } else {
            None
        };

        let drawer = self.render_drawer(selected_bench.as_ref(), cx);

        h_flex()
            .id("frappe-studio-dashboard")
            .key_context("FrappeStudioDashboard")
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(cx.theme().colors().editor_background)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.as_str();
                let mods = &event.keystroke.modifiers;
                if key == "escape" && this.active_drawer != ActiveDrawer::None {
                    this.close_drawer(cx);
                    return;
                }
                if this.active_drawer != ActiveDrawer::None {
                    return;
                }
                let primary_mod = mods.control || mods.platform;
                if (key == "/" && !mods.modified()) || (primary_mod && key == "f") {
                    this.rail_collapsed = false;
                    let handle = this.inputs.bench_filter.read(cx).focus_handle(cx);
                    window.focus(&handle, cx);
                    cx.notify();
                } else if primary_mod && key == "r" {
                    this.store.update(cx, |store, cx| store.refresh_all(cx));
                } else if primary_mod && key == "1" {
                    this.set_active_tab(DashboardTab::Sites, cx);
                } else if primary_mod && key == "2" {
                    this.set_active_tab(DashboardTab::Apps, cx);
                } else if primary_mod && key == "3" {
                    this.set_active_tab(DashboardTab::Config, cx);
                } else if primary_mod && key == "4" {
                    this.set_active_tab(DashboardTab::Activity, cx);
                }
            }))
            .child(self.render_left_rail(cx))
            .child(
                div()
                    .id("frappe-studio-detail")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .overflow_x_hidden()
                    .child(
                        v_flex()
                            .w_full()
                            .min_w_0()
                            .p_4()
                            .gap_3()
                            .when_some(notice, |pane, (message, level)| {
                                let severity = match level {
                                    NoticeLevel::Success => Severity::Success,
                                    NoticeLevel::Warning => Severity::Warning,
                                    NoticeLevel::Error => Severity::Error,
                                    NoticeLevel::Info => Severity::Info,
                                };
                                pane.child(
                                    Banner::new()
                                        .severity(severity)
                                        .wrap_content(true)
                                        .child(Label::new(message).size(LabelSize::Small))
                                        .action_slot(
                                            Button::new("dismiss-notice", "Dismiss")
                                                .style(ButtonStyle::Subtle)
                                                .size(ButtonSize::Compact)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.store.update(cx, |store, cx| {
                                                        store.clear_notice(cx);
                                                    });
                                                })),
                                        ),
                                )
                            })
                            .when(is_busy, |pane| {
                                let show_logs_jump = self.active_tab != DashboardTab::Activity;
                                pane.child(
                                    h_flex()
                                        .w_full()
                                        .min_w_0()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .px_3()
                                        .py_1p5()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(cx.theme().colors().border_variant)
                                        .bg(cx.theme().colors().element_background)
                                        .child(
                                            h_flex()
                                                .flex_1()
                                                .min_w_0()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    Icon::new(IconName::LoadCircle)
                                                        .size(IconSize::Small)
                                                        .color(Color::Accent)
                                                        .with_rotate_animation(2),
                                                )
                                                .child(
                                                    Label::new(format!(
                                                        "Running: {}…",
                                                        busy_label
                                                            .as_deref()
                                                            .unwrap_or("operation")
                                                    ))
                                                    .size(LabelSize::Small)
                                                    .color(Color::Accent),
                                                ),
                                        )
                                        .when(show_logs_jump, |row| {
                                            row.child(
                                                Button::new(
                                                    "busy-view-activity",
                                                    "View Live Logs",
                                                )
                                                .style(ButtonStyle::Outlined)
                                                .size(ButtonSize::Compact)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.set_active_tab(
                                                        DashboardTab::Activity,
                                                        cx,
                                                    );
                                                })),
                                            )
                                        }),
                                )
                            })
                            .child(match selected_bench {
                                None if is_loading => h_flex()
                                    .w_full()
                                    .min_w_0()
                                    .items_center()
                                    .gap_2()
                                    .p_6()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(cx.theme().colors().border_variant)
                                    .bg(cx.theme().colors().surface_background)
                                    .child(
                                        Icon::new(IconName::LoadCircle)
                                            .size(IconSize::Small)
                                            .color(Color::Accent)
                                            .with_rotate_animation(2),
                                    )
                                    .child(
                                        Label::new("Discovering local Frappe benches…")
                                            .size(LabelSize::Small)
                                            .color(Color::Muted),
                                    )
                                    .into_any_element(),
                                None => v_flex()
                                    .w_full()
                                    .min_w_0()
                                    .p_6()
                                    .gap_2()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(cx.theme().colors().border_variant)
                                    .bg(cx.theme().colors().surface_background)
                                    .child(
                                        Label::new("No bench selected")
                                            .size(LabelSize::Large)
                                            .weight(gpui::FontWeight::SEMIBOLD),
                                    )
                                    .child(
                                        div().w_full().min_w_0().child(
                                            Label::new("Initialize a new isolated Frappe bench with dedicated ports, or register an existing bench directory from disk.")
                                                .size(LabelSize::Small)
                                                .color(Color::Muted),
                                        ),
                                    )
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .flex_wrap()
                                            .gap_2()
                                            .child(
                                                Button::new("empty-create-bench", "Create Bench")
                                                    .style(ButtonStyle::Tinted(TintColor::Accent))
                                                    .start_icon(
                                                        Icon::new(IconName::Plus)
                                                            .size(IconSize::Small),
                                                    )
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.open_drawer(
                                                            ActiveDrawer::NewBench,
                                                            window,
                                                            cx,
                                                        );
                                                    })),
                                            )
                                            .child(
                                                Button::new(
                                                    "empty-add-bench",
                                                    "Add Existing Bench…",
                                                )
                                                .style(ButtonStyle::Outlined)
                                                .start_icon(
                                                    Icon::new(IconName::Folder)
                                                        .size(IconSize::Small),
                                                )
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.pick_and_add_existing_bench(window, cx);
                                                })),
                                            ),
                                    )
                                    .into_any_element(),
                                Some(bench) => v_flex()
                                    .w_full()
                                    .min_w_0()
                                    .gap_3()
                                    .child(self.render_bench_header(&bench, cx))
                                    .child(
                                        h_flex()
                                            .w_full()
                                            .flex_wrap()
                                            .gap_1()
                                            .border_b_1()
                                            .border_color(cx.theme().colors().border_variant)
                                            .child(tab_button(
                                                "tab-sites",
                                                format!("Sites ({})", bench.sites.len()),
                                                DashboardTab::Sites,
                                                None,
                                                cx,
                                            ))
                                            .child(tab_button(
                                                "tab-apps",
                                                format!("Apps ({})", bench.apps.len()),
                                                DashboardTab::Apps,
                                                None,
                                                cx,
                                            ))
                                            .child(tab_button(
                                                "tab-config",
                                                "Ports & Config".to_string(),
                                                DashboardTab::Config,
                                                None,
                                                cx,
                                            ))
                                            .child(tab_button(
                                                "tab-activity",
                                                format!("Activity ({ops_count})"),
                                                DashboardTab::Activity,
                                                activity_badge,
                                                cx,
                                            )),
                                    )
                                    .child(match self.active_tab {
                                        DashboardTab::Sites => {
                                            self.render_sites_tab(&bench, cx).into_any_element()
                                        }
                                        DashboardTab::Apps => {
                                            self.render_apps_tab(&bench, cx).into_any_element()
                                        }
                                        DashboardTab::Config => {
                                            self.render_config_tab(&bench, cx).into_any_element()
                                        }
                                        DashboardTab::Activity => {
                                            self.render_activity_tab(&bench, cx).into_any_element()
                                        }
                                    })
                                    .into_any_element(),
                            }),
                    ),
            )
            .when_some(drawer, |root, modal| root.child(modal))
    }
}
