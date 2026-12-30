use std::path::PathBuf;

use frappe_studio_core::{
    APP_PRESETS, AppInfo, BackupSiteInput, BenchInfo, BenchManager, BenchRunMode, BenchSource,
    CreateAppInput, CreateBenchInput, CreateSiteInput, DropSiteInput, GetAppInput,
    HealthItemStatus, HealthReport, RestoreSiteInput, SiteAppsStatus, SiteInfo,
    pilot::{default_pilot_benches_dir, locate_pilot},
    site_manager::site_browser_url,
};
use gpui::{
    App, ClipboardItem, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, PathPromptOptions, Render, SharedString, Styled,
    Subscription, WeakEntity, Window, px,
};
use ui::{
    Button, ButtonSize, ButtonStyle, Checkbox, Icon, IconName, IconSize, Label, LabelSize,
    TintColor, ToggleState, Tooltip, prelude::*,
};
use ui_input::InputField;
use util::ResultExt as _;
use workspace::{Item, OpenOptions, Workspace};

use crate::{
    bench_status_icon, format_short_path, shorten_version,
    state::{ActivityEntry, ActivityStatus, NoticeLevel, StudioStore},
    status_color,
};

const NODE_VERSION_PRESETS: &[&str] = &["24", "22", "20", "18"];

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
    app_target_site: Entity<InputField>,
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
            bench_filter: cx.new(|cx| InputField::new(window, cx, "Search benches…")),
            new_bench_name: cx
                .new(|cx| InputField::new(window, cx, "my-frappe-bench").label("Bench name")),
            new_bench_parent,
            new_bench_branch,
            new_bench_python: cx
                .new(|cx| InputField::new(window, cx, "Auto (3.14 / 3.12)").label("Python version")),
            new_bench_node: cx
                .new(|cx| InputField::new(window, cx, "Auto (24 / 20)").label("Node.js version")),
            existing_bench_path: cx.new(|cx| {
                InputField::new(window, cx, "/home/user/frappe-bench").label("Bench directory")
            }),
            db_username: cx.new(|cx| InputField::new(window, cx, "root").label("Root username")),
            db_password: cx.new(|cx| {
                InputField::new(window, cx, "MariaDB root password")
                    .label("Root password")
                    .masked(true)
            }),
            site_name: cx
                .new(|cx| InputField::new(window, cx, "demo.localhost").label("Site name")),
            site_admin_password: cx.new(|cx| {
                InputField::new(window, cx, "Administrator password")
                    .label("Administrator password")
                    .masked(true)
            }),
            site_install_apps: cx.new(|cx| {
                InputField::new(window, cx, "Optional apps, comma-separated (e.g. erpnext)")
                    .label("Install apps")
            }),
            restore_db_path: cx.new(|cx| {
                InputField::new(window, cx, "/path/to/database.sql.gz")
                    .label("Database backup (.sql / .sql.gz)")
            }),
            restore_public_files: cx.new(|cx| {
                InputField::new(window, cx, "Optional public files .tar")
                    .label("Public files archive (optional)")
            }),
            restore_private_files: cx.new(|cx| {
                InputField::new(window, cx, "Optional private files .tar")
                    .label("Private files archive (optional)")
            }),
            drop_confirm: cx.new(|cx| {
                InputField::new(window, cx, "Type the exact site name to confirm")
                    .label("Confirmation")
            }),
            app_name: cx.new(|cx| {
                InputField::new(window, cx, "my_custom_app").label("App name (snake_case)")
            }),
            app_title: cx
                .new(|cx| InputField::new(window, cx, "My Custom App").label("App title")),
            app_description: cx
                .new(|cx| InputField::new(window, cx, "Short description").label("Description")),
            app_publisher: cx
                .new(|cx| InputField::new(window, cx, "Publisher name").label("Publisher")),
            app_email: cx
                .new(|cx| InputField::new(window, cx, "dev@example.com").label("Publisher email")),
            app_license,
            app_target_site: cx.new(|cx| {
                InputField::new(window, cx, "Optional site to install onto")
                    .label("Install on site (optional)")
            }),
            get_app_source: cx.new(|cx| {
                InputField::new(
                    window,
                    cx,
                    "Git URL or app name (e.g. https://github.com/frappe/erpnext)",
                )
                .label("Repository URL or app name")
            }),
            get_app_branch: cx.new(|cx| {
                InputField::new(window, cx, "Optional branch (e.g. version-16)")
                    .label("Branch (optional)")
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
    show_health_details: bool,
    new_bench_manager: BenchManager,
    new_bench_database: &'static str,
    new_bench_skip_assets: bool,
    drop_backup_before_drop: bool,
    create_app_git_repo: bool,
    create_app_github_workflow: bool,
    inputs: FormInputs,
    _store_subscription: Subscription,
}

impl FrappeStudioDashboard {
    pub fn new(
        workspace: WeakEntity<Workspace>,
        store: Entity<StudioStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let store_subscription = cx.observe(&store, |_, _, cx| cx.notify());
        store.update(cx, |store, cx| {
            if store.benches.is_empty() || store.health.is_none() {
                store.refresh_all(cx);
            } else if let Some(selected) = store.selected_bench_path.clone() {
                store.ensure_site_apps_loaded(&selected, cx);
            }
        });
        let inputs = FormInputs::new(window, cx);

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
            show_health_details: false,
            new_bench_manager: default_manager,
            new_bench_database: "mariadb",
            new_bench_skip_assets: false,
            drop_backup_before_drop: true,
            create_app_git_repo: true,
            create_app_github_workflow: false,
            inputs,
            _store_subscription: store_subscription,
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

    fn open_drawer(&mut self, drawer: ActiveDrawer, window: &mut Window, cx: &mut Context<Self>) {
        if let ActiveDrawer::DropSite { .. } = &drawer {
            self.drop_backup_before_drop = true;
            self.inputs.drop_confirm.update(cx, |field, cx| {
                field.clear(window, cx);
            });
        }
        self.active_drawer = drawer;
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
        let db_auth_summary = store.db_auth_summary(cx);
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
        let is_comfortable = self.density == UiDensity::Comfortable;
        let is_compact = self.density == UiDensity::Compact;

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
            .child(self.render_health_bar(health.as_ref(), is_refreshing_health, cx))
            .child(div().w_full().min_w_0().child(self.inputs.bench_filter.clone()))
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
                                            .color(Color::Muted),
                                    ),
                            )
                            .child(
                                div().flex_1().min_w_0().overflow_hidden().child(
                                    Label::new("Attach MCP Server")
                                        .size(LabelSize::Small)
                                        .truncate(),
                                ),
                            ),
                    )
                    .child(
                        div().w_full().pt_1().child(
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
                                        .id("density-comfortable")
                                        .flex_1()
                                        .min_w_0()
                                        .justify_center()
                                        .items_center()
                                        .px_2()
                                        .py_1()
                                        .rounded_sm()
                                        .border_1()
                                        .border_color(if is_comfortable {
                                            cx.theme().colors().border
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .bg(if is_comfortable {
                                            cx.theme().colors().element_selected
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .cursor_pointer()
                                        .when(!is_comfortable, |el| {
                                            el.hover(|style| {
                                                style.bg(cx.theme().colors().element_hover)
                                            })
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.density = UiDensity::Comfortable;
                                            cx.notify();
                                        }))
                                        .child(
                                            Label::new("Comfortable")
                                                .size(LabelSize::XSmall)
                                                .weight(if is_comfortable {
                                                    gpui::FontWeight::MEDIUM
                                                } else {
                                                    gpui::FontWeight::NORMAL
                                                })
                                                .color(if is_comfortable {
                                                    Color::Default
                                                } else {
                                                    Color::Muted
                                                })
                                                .truncate(),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .id("density-compact")
                                        .flex_1()
                                        .min_w_0()
                                        .justify_center()
                                        .items_center()
                                        .px_2()
                                        .py_1()
                                        .rounded_sm()
                                        .border_1()
                                        .border_color(if is_compact {
                                            cx.theme().colors().border
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .bg(if is_compact {
                                            cx.theme().colors().element_selected
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .cursor_pointer()
                                        .when(!is_compact, |el| {
                                            el.hover(|style| {
                                                style.bg(cx.theme().colors().element_hover)
                                            })
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.density = UiDensity::Compact;
                                            cx.notify();
                                        }))
                                        .child(
                                            Label::new("Compact")
                                                .size(LabelSize::XSmall)
                                                .weight(if is_compact {
                                                    gpui::FontWeight::MEDIUM
                                                } else {
                                                    gpui::FontWeight::NORMAL
                                                })
                                                .color(if is_compact {
                                                    Color::Default
                                                } else {
                                                    Color::Muted
                                                })
                                                .truncate(),
                                        ),
                                ),
                        ),
                    ),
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
                    .id("health-bar-trigger")
                    .w_full()
                    .min_w_0()
                    .justify_between()
                    .gap_1()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_health_details = !this.show_health_details;
                        cx.notify();
                    }))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .gap_1p5()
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
                            ),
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
                                        entry.child(
                                            div().w_full().min_w_0().child(
                                                Label::new(guidance)
                                                    .size(LabelSize::XSmall)
                                                    .color(Color::Muted),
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
                let parent_picker = self.render_path_picker_row(
                    "browse-new-bench-parent",
                    self.inputs.new_bench_parent.clone(),
                    false,
                    true,
                    "Select parent directory for new bench",
                    cx,
                );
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
                    .child(div().w_full().min_w_0().child(self.inputs.new_bench_name.clone()))
                    .when(is_pilot, |form| {
                        form.child(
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
                                ),
                        )
                    })
                    .when(!is_pilot, |form| {
                        form.child(parent_picker).child(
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
                                    let input = CreateBenchInput {
                                        manager: this.new_bench_manager,
                                        name: this.inputs.new_bench_name.read(cx).text(cx),
                                        parent_dir: PathBuf::from(
                                            this.inputs.new_bench_parent.read(cx).text(cx).trim(),
                                        ),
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
                let bench_path = bench?.realpath.clone();
                let body = v_flex()
                    .gap_2p5()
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
                                        let install_apps: Vec<String> = this
                                            .inputs
                                            .site_install_apps
                                            .read(cx)
                                            .text(cx)
                                            .split(',')
                                            .map(str::trim)
                                            .filter(|item| !item.is_empty())
                                            .map(str::to_string)
                                            .collect();
                                        let input = CreateSiteInput {
                                            site_name: this.inputs.site_name.read(cx).text(cx),
                                            admin_password: this
                                                .inputs
                                                .site_admin_password
                                                .read(cx)
                                                .text(cx),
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
                let bench_path = bench?.realpath.clone();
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
                                        let input = RestoreSiteInput {
                                            site_name: site_name.clone(),
                                            db_backup_path: PathBuf::from(
                                                this.inputs
                                                    .restore_db_path
                                                    .read(cx)
                                                    .text(cx)
                                                    .trim(),
                                            ),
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
                let bench_path = bench?.realpath.clone();
                let site_name = site_name.clone();
                let backup_before_drop = self.drop_backup_before_drop;
                let confirmed =
                    self.inputs.drop_confirm.read(cx).text(cx).trim() == site_name.as_str();
                let title = format!("Drop Site: {site_name}");
                let warning_text = format!(
                    "This permanently deletes site `{site_name}` and its MariaDB database. Type `{site_name}` below to confirm."
                );
                let body = v_flex()
                    .gap_2p5()
                    .child(
                        div().w_full().min_w_0().child(
                            Label::new(warning_text)
                                .size(LabelSize::Small)
                                .color(Color::Warning),
                        ),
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
                let bench_path = bench?.realpath.clone();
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
                    .child(div().w_full().min_w_0().child(self.inputs.app_target_site.clone()))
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
                                        let input = CreateAppInput {
                                            app_name: this.inputs.app_name.read(cx).text(cx),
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
                                            target_site: non_empty(
                                                this.inputs.app_target_site.read(cx).text(cx),
                                            ),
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
                                .style(ButtonStyle::Subtle)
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
                                        let input = GetAppInput {
                                            source: this.inputs.get_app_source.read(cx).text(cx),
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
                                    .id("bench-header-copy-path")
                                    .w_full()
                                    .min_w_0()
                                    .gap_1()
                                    .cursor_pointer()
                                    .tooltip(Tooltip::text(format!(
                                        "Copy bench path: {path_to_copy}"
                                    )))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            path_to_copy.clone(),
                                        ));
                                        this.store.update(cx, |store, cx| {
                                            store.set_notice(
                                                "Bench path copied to clipboard.",
                                                NoticeLevel::Success,
                                                cx,
                                            );
                                        });
                                    }))
                                    .child(
                                        div().flex_1().min_w_0().overflow_hidden().child(
                                            Label::new(bench.path.display().to_string())
                                                .size(LabelSize::XSmall)
                                                .color(Color::Muted)
                                                .buffer_font(cx)
                                                .truncate_middle(),
                                        ),
                                    )
                                    .child(
                                        div().flex_shrink_0().child(
                                            Icon::new(IconName::Copy)
                                                .size(IconSize::XSmall)
                                                .color(Color::Muted),
                                        ),
                                    ),
                            )
                            .child(h_flex().w_full().flex_wrap().gap_1().children(meta_pills)),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .flex_wrap()
                            .gap_1()
                            .when(!is_running, |bar| {
                                bar.child(
                                    Button::new("bench-start", "Start")
                                        .style(ButtonStyle::Filled)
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
                                            .style(ButtonStyle::Subtle)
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
                                            .style(ButtonStyle::Subtle)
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
                                        .style(ButtonStyle::Filled)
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
                                        .style(ButtonStyle::Subtle)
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
                                    .style(ButtonStyle::Subtle)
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
                                    .style(ButtonStyle::Subtle)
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
                    .gap_1()
                    .child(
                        Button::new("bench-migrate", "Migrate All")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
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
                            .start_icon(Icon::new(IconName::Debug).size(IconSize::XSmall))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.store.update(cx, |store, cx| {
                                    store.setup_debugger_action(bench_for_debugger.clone(), cx);
                                });
                            })),
                    )
                    .when(is_manual, |bar| {
                        bar.child(
                            Button::new("bench-unregister", "Unregister Bench")
                                .style(ButtonStyle::Subtle)
                                .size(ButtonSize::Compact)
                                .start_icon(Icon::new(IconName::Trash).size(IconSize::XSmall))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.update(cx, |store, cx| {
                                        store.unregister_manual_bench(
                                            bench_for_unregister.clone(),
                                            cx,
                                        );
                                    });
                                })),
                        )
                    }),
            )
            .when_some(bench.diagnostic.clone(), |header, diag| {
                header.child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_start()
                        .gap_1p5()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .border_1()
                        .border_color(cx.theme().colors().border_variant)
                        .bg(cx.theme().colors().surface_background)
                        .child(
                            div().pt(px(2.)).flex_shrink_0().child(
                                Icon::new(IconName::Warning)
                                    .size(IconSize::Small)
                                    .color(Color::Warning),
                            ),
                        )
                        .child(
                            div().flex_1().min_w_0().child(
                                Label::new(diag)
                                    .size(LabelSize::Small)
                                    .color(Color::Warning),
                            ),
                        ),
                )
            })
            .when(!bench.port_conflicts.is_empty(), |header| {
                header.child(
                    h_flex()
                        .w_full()
                        .min_w_0()
                        .items_start()
                        .gap_1p5()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .border_1()
                        .border_color(cx.theme().colors().border_variant)
                        .bg(cx.theme().colors().surface_background)
                        .child(
                            div().pt(px(2.)).flex_shrink_0().child(
                                Icon::new(IconName::Warning)
                                    .size(IconSize::Small)
                                    .color(Color::Warning),
                            ),
                        )
                        .child(
                            div().flex_1().min_w_0().child(
                                Label::new(format!(
                                    "{} port conflict(s) detected — open Ports & Config to inspect or reassign.",
                                    bench.port_conflicts.len()
                                ))
                                .size(LabelSize::Small)
                                .color(Color::Warning),
                            ),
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
                    .justify_between()
                    .gap_2()
                    .child(
                        Label::new(format!("Sites ({})", bench.sites.len()))
                            .weight(gpui::FontWeight::SEMIBOLD),
                    )
                    .child(
                        Button::new("sites-new", "New Site")
                            .style(ButtonStyle::Filled)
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
                                .style(ButtonStyle::Filled)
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
        let url_btn = url.clone();
        let bench_for_apps = bench.realpath.clone();
        let site_for_apps = site.name.clone();
        let bench_for_console = bench.clone();
        let site_for_console = site.name.clone();
        let bench_for_migrate = bench.realpath.clone();
        let site_for_migrate = site.name.clone();
        let bench_for_cache = bench.realpath.clone();
        let site_for_cache = site.name.clone();
        let bench_for_backup = bench.realpath.clone();
        let site_for_backup = site.name.clone();
        let site_for_restore = site.name.clone();
        let site_for_drop = site.name.clone();
        let compact = self.density == UiDensity::Compact;

        let apps_view = match site.apps_status {
            SiteAppsStatus::Idle => Label::new("Apps not queried yet")
                .size(LabelSize::XSmall)
                .color(Color::Muted)
                .into_any_element(),
            SiteAppsStatus::Loading => Label::new("Loading installed apps…")
                .size(LabelSize::XSmall)
                .color(Color::Muted)
                .into_any_element(),
            SiteAppsStatus::DbOffline => h_flex()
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
                .into_any_element(),
            SiteAppsStatus::Ok => {
                let apps = site.installed_apps.as_deref().unwrap_or(&[]);
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        Label::new(format!(
                            "Installed ({}):",
                            apps.len()
                        ))
                        .size(LabelSize::XSmall)
                        .color(Color::Muted),
                    )
                    .children(apps.iter().map(|name| mono_pill(name.clone(), Color::Default, cx)))
                    .into_any_element()
            }
        };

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
                            .tooltip(Tooltip::text(format!("Open {url}")))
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
                    .child(if site.developer_mode {
                        mono_pill("developer_mode", Color::Accent, cx)
                    } else {
                        pill("production", Color::Muted, cx)
                    }),
            )
            .child(div().w_full().min_w_0().child(apps_view))
            .child(
                h_flex()
                    .w_full()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        Button::new(SharedString::from(format!("site-open-{}", site.name)), "Open")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .start_icon(Icon::new(IconName::ArrowUpRight).size(IconSize::XSmall))
                            .on_click(move |_, _, cx| {
                                cx.open_url(&url_btn);
                            }),
                    )
                    .child(
                        Button::new(
                            SharedString::from(format!("site-migrate-{}", site.name)),
                            "Migrate",
                        )
                        .style(ButtonStyle::Subtle)
                        .size(ButtonSize::Compact)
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
                        .style(ButtonStyle::Subtle)
                        .size(ButtonSize::Compact)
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
                            SharedString::from(format!("site-backup-{}", site.name)),
                            "Backup",
                        )
                        .style(ButtonStyle::Subtle)
                        .size(ButtonSize::Compact)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.active_tab = DashboardTab::Activity;
                            this.store.update(cx, |store, cx| {
                                store.backup_site_action(
                                    bench_for_backup.clone(),
                                    BackupSiteInput {
                                        site_name: site_for_backup.clone(),
                                        with_files: true,
                                    },
                                    cx,
                                );
                            });
                        })),
                    )
                    .child(
                        Button::new(
                            SharedString::from(format!("site-restore-{}", site.name)),
                            "Restore",
                        )
                        .style(ButtonStyle::Subtle)
                        .size(ButtonSize::Compact)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_drawer(
                                ActiveDrawer::RestoreSite {
                                    site_name: site_for_restore.clone(),
                                },
                                window,
                                cx,
                            );
                        })),
                    )
                    .child(
                        Button::new(
                            SharedString::from(format!("site-console-{}", site.name)),
                            "Console",
                        )
                        .style(ButtonStyle::Subtle)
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
                    .child(
                        Button::new(
                            SharedString::from(format!("site-refresh-apps-{}", site.name)),
                            "Refresh Apps",
                        )
                        .style(ButtonStyle::Subtle)
                        .size(ButtonSize::Compact)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.store.update(cx, |store, cx| {
                                store.load_site_apps(
                                    bench_for_apps.clone(),
                                    site_for_apps.clone(),
                                    cx,
                                );
                            });
                        })),
                    )
                    .child(
                        Button::new(SharedString::from(format!("site-drop-{}", site.name)), "Drop")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .start_icon(Icon::new(IconName::Trash).size(IconSize::XSmall))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_drawer(
                                    ActiveDrawer::DropSite {
                                        site_name: site_for_drop.clone(),
                                    },
                                    window,
                                    cx,
                                );
                            })),
                    ),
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
                    .justify_between()
                    .gap_2()
                    .child(
                        Label::new(format!("Apps ({})", bench.apps.len()))
                            .weight(gpui::FontWeight::SEMIBOLD),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .child(
                                Button::new("apps-get", "Get App")
                                    .style(ButtonStyle::Subtle)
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
                                    .style(ButtonStyle::Filled)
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
        let remove_disabled = is_core || !blocking_sites.is_empty() || unverified_sites > 0;
        let blocking_note = if is_core {
            None
        } else if !blocking_sites.is_empty() {
            Some(format!("Installed on: {}", blocking_sites.join(", ")))
        } else if has_offline {
            Some("MariaDB offline — cannot verify installed sites".to_string())
        } else if unverified_sites > 0 {
            Some("Checking sites…".to_string())
        } else {
            None
        };
        let compact = self.density == UiDensity::Compact;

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
                    .gap_1()
                    .child(
                        Button::new(
                            SharedString::from(format!("app-open-{}", app.name)),
                            "Open Folder",
                        )
                        .style(ButtonStyle::Subtle)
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
                    .when(!is_core && !bench.sites.is_empty(), |row| {
                        row.children(bench.sites.iter().map(|site| {
                            let is_installed = site
                                .installed_apps
                                .as_ref()
                                .is_some_and(|apps| apps.iter().any(|name| name == &app.name));
                            let site_name = site.name.clone();
                            let bench_site_op = bench.realpath.clone();
                            let app_site_op = app.name.clone();

                            Button::new(
                                SharedString::from(format!(
                                    "app-site-{}-{}",
                                    app.name, site.name
                                )),
                                if is_installed {
                                    format!("Uninstall from {}", site.name)
                                } else {
                                    format!("Install on {}", site.name)
                                },
                            )
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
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
                        }))
                    })
                    .when(!is_core, |row| {
                        let bench_remove = bench_path.clone();
                        let app_remove = app_name.clone();
                        row.child(
                            Button::new(
                                SharedString::from(format!("app-remove-{}", app.name)),
                                "Remove App",
                            )
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .start_icon(Icon::new(IconName::Trash).size(IconSize::XSmall))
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
                        )
                    }),
            )
            .when_some(blocking_note, |row, note| {
                row.child(
                    div().w_full().min_w_0().child(
                        Label::new(note)
                            .size(LabelSize::XSmall)
                            .color(Color::Muted),
                    ),
                )
            })
            .into_any_element()
    }

    fn render_config_tab(&self, bench: &BenchInfo, cx: &mut Context<Self>) -> impl IntoElement {
        let bench_for_reassign = bench.realpath.clone();
        let bench_for_node_save = bench.realpath.clone();
        let bench_for_node_auto = bench.realpath.clone();
        let bench_for_debugger = bench.realpath.clone();
        let current_override = bench.node_version_override.clone();

        v_flex()
            .w_full()
            .min_w_0()
            .gap_3()
            .child(Label::new("Ports & Config").weight(gpui::FontWeight::SEMIBOLD))
            .when(!bench.port_conflicts.is_empty(), |section| {
                section.child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .p_3()
                        .gap_1()
                        .rounded_md()
                        .border_1()
                        .border_color(cx.theme().colors().border_variant)
                        .bg(cx.theme().colors().surface_background)
                        .child(
                            h_flex()
                                .gap_1p5()
                                .child(
                                    Icon::new(IconName::Warning)
                                        .size(IconSize::Small)
                                        .color(Color::Warning),
                                )
                                .child(
                                    Label::new("Port conflict detected")
                                        .weight(gpui::FontWeight::SEMIBOLD)
                                        .color(Color::Warning),
                                ),
                        )
                        .children(bench.port_conflicts.iter().map(|conflict| {
                            div().w_full().min_w_0().child(
                                Label::new(format!("• {conflict}"))
                                    .size(LabelSize::Small)
                                    .color(Color::Warning),
                            )
                        })),
                )
            })
            .child(
                h_flex().w_full().flex_wrap().gap_2().children([
                    config_stat_card(
                        "webserver_port",
                        bench
                            .ports
                            .map(|ports| ports.webserver_port.to_string())
                            .unwrap_or_else(|| "Not set".to_string()),
                        cx,
                    ),
                    config_stat_card(
                        "socketio_port",
                        bench
                            .ports
                            .map(|ports| ports.socketio_port.to_string())
                            .unwrap_or_else(|| "Not set".to_string()),
                        cx,
                    ),
                    config_stat_card(
                        "redis_cache",
                        bench
                            .ports
                            .map(|ports| ports.redis_cache_port.to_string())
                            .unwrap_or_else(|| "Not set".to_string()),
                        cx,
                    ),
                    config_stat_card(
                        "redis_queue",
                        bench
                            .ports
                            .map(|ports| ports.redis_queue_port.to_string())
                            .unwrap_or_else(|| "Not set".to_string()),
                        cx,
                    ),
                    config_stat_card(
                        "dns_multitenant",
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
                                        Label::new(if bench.manager == BenchManager::Pilot {
                                            "Pilot Configuration (`bench.toml`)"
                                        } else {
                                            "Isolate bench ports"
                                        })
                                        .weight(gpui::FontWeight::SEMIBOLD),
                                    )
                                    .child(
                                        div().w_full().min_w_0().child(
                                            Label::new(if bench.manager == BenchManager::Pilot {
                                                "Pilot manages ports, workers, and services in `bench.toml` (edit `bench.toml` or use Pilot Admin UI)."
                                            } else {
                                                "Writes timestamped .bak backups of common_site_config.json and Procfile before assigning a free 4-port block."
                                            })
                                            .size(LabelSize::Small)
                                            .color(Color::Muted),
                                        ),
                                    ),
                            )
                            .when(bench.manager == BenchManager::Bench, |row| {
                                row.child(
                                    div().flex_shrink_0().child(
                                        Button::new("config-reassign-ports", "Reassign Ports")
                                            .style(ButtonStyle::Subtle)
                                            .disabled(bench.status.is_running())
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.active_tab = DashboardTab::Activity;
                                                this.store.update(cx, |store, cx| {
                                                    store.reassign_ports_action(
                                                        bench_for_reassign.clone(),
                                                        cx,
                                                    );
                                                });
                                            })),
                                    ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .h(px(1.))
                            .w_full()
                            .bg(cx.theme().colors().border_variant),
                    )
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
                                            ButtonStyle::Filled
                                        } else {
                                            ButtonStyle::Subtle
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
                                            ButtonStyle::Filled
                                        } else {
                                            ButtonStyle::Subtle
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
                                                .style(ButtonStyle::Subtle)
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
                    .child(
                        div()
                            .h(px(1.))
                            .w_full()
                            .bg(cx.theme().colors().border_variant),
                    )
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
                                        .style(ButtonStyle::Filled)
                                        .size(ButtonSize::Compact)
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
        let operations = self.store.read(cx).operations.clone();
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
                    .justify_between()
                    .gap_2()
                    .child(
                        Label::new(format!("Activity ({})", operations.len()))
                            .weight(gpui::FontWeight::SEMIBOLD),
                    )
                    .when(!operations.is_empty(), |row| {
                        row.child(
                            Button::new("activity-clear", "Clear")
                                .style(ButtonStyle::Subtle)
                                .size(ButtonSize::Compact)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.store.update(cx, |store, cx| store.clear_operations(cx));
                                })),
                        )
                    }),
            )
            .child(if operations.is_empty() {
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
                        Label::new("No activity recorded yet").weight(gpui::FontWeight::SEMIBOLD),
                    )
                    .child(
                        div().w_full().min_w_0().child(
                            Label::new("Streaming logs for migrations, asset builds, cache clears, backups, and app commands appear here.")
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
                                    .style(ButtonStyle::Subtle)
                                    .size(ButtonSize::Compact)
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
                                    .style(ButtonStyle::Subtle)
                                    .size(ButtonSize::Compact)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.store.update(cx, |store, cx| {
                                            store.build_assets_action(bench_for_build.clone(), cx);
                                        });
                                    })),
                            )
                            .child(
                                Button::new("act-quick-cache", "Clear Cache")
                                    .style(ButtonStyle::Subtle)
                                    .size(ButtonSize::Compact)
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
                    .children(operations.iter().map(|entry| render_operation_card(entry, cx)))
            })
    }
}

fn render_operation_card(entry: &ActivityEntry, cx: &App) -> gpui::AnyElement {
    let status_color = match entry.status {
        ActivityStatus::Running => Color::Accent,
        ActivityStatus::Succeeded => Color::Success,
        ActivityStatus::Failed => Color::Error,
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
                .justify_between()
                .gap_2()
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_1p5()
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
                    Label::new(entry.updated_at.clone())
                        .size(LabelSize::XSmall)
                        .buffer_font(cx)
                        .color(Color::Muted),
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
        .when(!entry.output_lines.is_empty(), |card| {
            card.child(
                v_flex()
                    .w_full()
                    .min_w_0()
                    .p_2()
                    .gap_0p5()
                    .rounded_sm()
                    .bg(cx.theme().colors().editor_background)
                    .overflow_hidden()
                    .children(entry.output_lines.iter().map(|line| {
                        div().w_full().min_w_0().child(
                            Label::new(line.clone())
                                .size(LabelSize::XSmall)
                                .buffer_font(cx)
                                .color(Color::Default),
                        )
                    })),
            )
        })
        .into_any_element()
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
        .child(
            Label::new(label.to_string())
                .size(LabelSize::XSmall)
                .buffer_font(cx)
                .color(Color::Muted),
        )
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
        let is_busy = store.is_busy;
        let busy_label = store.busy_label.clone();
        let ops_count = store.operations.len();

        let tab_button =
            |id: &'static str, label: String, tab: DashboardTab, cx: &mut Context<Self>| {
                let active = self.active_tab == tab;
                Button::new(id, label)
                    .style(if active {
                        ButtonStyle::Filled
                    } else {
                        ButtonStyle::Subtle
                    })
                    .size(ButtonSize::Compact)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.set_active_tab(tab, cx);
                    }))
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
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && this.active_drawer != ActiveDrawer::None {
                    this.close_drawer(cx);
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
                                let color = match level {
                                    NoticeLevel::Success => Color::Success,
                                    NoticeLevel::Warning => Color::Warning,
                                    NoticeLevel::Error => Color::Error,
                                    NoticeLevel::Info => Color::Default,
                                };
                                pane.child(
                                    h_flex()
                                        .w_full()
                                        .min_w_0()
                                        .items_start()
                                        .justify_between()
                                        .gap_2()
                                        .px_3()
                                        .py_2()
                                        .rounded_md()
                                        .border_1()
                                        .border_color(cx.theme().colors().border_variant)
                                        .bg(cx.theme().colors().surface_background)
                                        .child(
                                            div().flex_1().min_w_0().child(
                                                Label::new(message)
                                                    .size(LabelSize::Small)
                                                    .color(color),
                                            ),
                                        )
                                        .child(
                                            div().flex_shrink_0().child(
                                                Button::new("dismiss-notice", "Dismiss")
                                                    .style(ButtonStyle::Subtle)
                                                    .size(ButtonSize::Compact)
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.store.update(cx, |store, cx| {
                                                            store.clear_notice(cx);
                                                        });
                                                    })),
                                            ),
                                        ),
                                )
                            })
                            .when(is_busy, |pane| {
                                pane.child(
                                    div()
                                        .w_full()
                                        .min_w_0()
                                        .px_3()
                                        .py_1p5()
                                        .rounded_md()
                                        .bg(cx.theme().colors().element_background)
                                        .child(
                                            Label::new(format!(
                                                "Running: {}…",
                                                busy_label.as_deref().unwrap_or("operation")
                                            ))
                                            .size(LabelSize::Small)
                                            .color(Color::Accent),
                                        ),
                                )
                            })
                            .child(match selected_bench {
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
                                                    .style(ButtonStyle::Filled)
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
                                                .style(ButtonStyle::Subtle)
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
                                            .gap_1p5()
                                            .child(tab_button(
                                                "tab-sites",
                                                format!("Sites ({})", bench.sites.len()),
                                                DashboardTab::Sites,
                                                cx,
                                            ))
                                            .child(tab_button(
                                                "tab-apps",
                                                format!("Apps ({})", bench.apps.len()),
                                                DashboardTab::Apps,
                                                cx,
                                            ))
                                            .child(tab_button(
                                                "tab-config",
                                                "Ports & Config".to_string(),
                                                DashboardTab::Config,
                                                cx,
                                            ))
                                            .child(tab_button(
                                                "tab-activity",
                                                format!("Activity ({ops_count})"),
                                                DashboardTab::Activity,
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
