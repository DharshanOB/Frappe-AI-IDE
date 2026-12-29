use std::path::PathBuf;

use frappe_studio_core::{
    APP_PRESETS, AppInfo, BackupSiteInput, BenchInfo, BenchRunMode, BenchSource, CreateAppInput,
    CreateBenchInput, CreateSiteInput, DropSiteInput, GetAppInput, HealthItemStatus,
    RestoreSiteInput, SiteAppsStatus, SiteInfo, site_manager::site_browser_url,
};
use gpui::{
    App, Context, Entity, EventEmitter, FocusHandle, Focusable, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, WeakEntity, Window, px,
};
use ui::{
    Button, ButtonSize, ButtonStyle, Checkbox, Icon, IconButton, IconName, IconSize, Label,
    LabelSize, ToggleState, Tooltip, prelude::*,
};
use ui_input::InputField;
use util::ResultExt as _;
use workspace::{Item, OpenOptions, Workspace};

use crate::{
    state::{NoticeLevel, StudioStore},
    status_color,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DashboardTab {
    #[default]
    Sites,
    Apps,
    Config,
    Activity,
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

        let new_bench_parent = cx.new(|cx| InputField::new(window, cx, "Parent directory"));
        new_bench_parent.update(cx, |field, cx| {
            field.set_text(&default_benches_parent, window, cx);
        });
        let new_bench_branch = cx.new(|cx| InputField::new(window, cx, "version-16"));
        new_bench_branch.update(cx, |field, cx| {
            field.set_text("version-16", window, cx);
        });
        let app_license = cx.new(|cx| InputField::new(window, cx, "MIT"));
        app_license.update(cx, |field, cx| {
            field.set_text("MIT", window, cx);
        });

        Self {
            bench_filter: cx.new(|cx| InputField::new(window, cx, "Filter benches…")),
            new_bench_name: cx.new(|cx| InputField::new(window, cx, "my-frappe-bench")),
            new_bench_parent,
            new_bench_branch,
            new_bench_python: cx.new(|cx| InputField::new(window, cx, "Auto (3.14 / 3.12)")),
            new_bench_node: cx.new(|cx| InputField::new(window, cx, "Auto (24 / 20)")),
            existing_bench_path: cx
                .new(|cx| InputField::new(window, cx, "/home/user/frappe-bench")),
            db_username: cx.new(|cx| InputField::new(window, cx, "root")),
            db_password: cx.new(|cx| {
                InputField::new(window, cx, "MariaDB root password").masked(true)
            }),
            site_name: cx.new(|cx| InputField::new(window, cx, "demo.localhost")),
            site_admin_password: cx
                .new(|cx| InputField::new(window, cx, "Administrator password").masked(true)),
            site_install_apps: cx
                .new(|cx| InputField::new(window, cx, "Optional apps, comma-separated (e.g. erpnext)")),
            restore_db_path: cx
                .new(|cx| InputField::new(window, cx, "/path/to/database.sql.gz")),
            restore_public_files: cx
                .new(|cx| InputField::new(window, cx, "Optional public files .tar")),
            restore_private_files: cx
                .new(|cx| InputField::new(window, cx, "Optional private files .tar")),
            drop_confirm: cx
                .new(|cx| InputField::new(window, cx, "Type the exact site name to confirm")),
            app_name: cx.new(|cx| InputField::new(window, cx, "my_custom_app")),
            app_title: cx.new(|cx| InputField::new(window, cx, "My Custom App")),
            app_description: cx.new(|cx| InputField::new(window, cx, "Short description")),
            app_publisher: cx.new(|cx| InputField::new(window, cx, "Publisher name")),
            app_email: cx.new(|cx| InputField::new(window, cx, "dev@example.com")),
            app_license,
            app_target_site: cx
                .new(|cx| InputField::new(window, cx, "Optional site to install onto")),
            get_app_source: cx.new(|cx| {
                InputField::new(window, cx, "Git URL or app name (e.g. https://github.com/frappe/erpnext)")
            }),
            get_app_branch: cx.new(|cx| InputField::new(window, cx, "Optional branch (e.g. version-16)")),
            node_override: cx.new(|cx| InputField::new(window, cx, "fnm Node version (e.g. 20 or 24)")),
        }
    }
}

pub struct FrappeStudioDashboard {
    workspace: WeakEntity<Workspace>,
    store: Entity<StudioStore>,
    focus_handle: FocusHandle,
    active_tab: DashboardTab,
    active_drawer: ActiveDrawer,
    show_health_details: bool,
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
            }
        });
        let inputs = FormInputs::new(window, cx);

        Self {
            workspace,
            store,
            focus_handle: cx.focus_handle(),
            active_tab: DashboardTab::Sites,
            active_drawer: ActiveDrawer::None,
            show_health_details: false,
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

    fn render_left_rail(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let filter_text = self.inputs.bench_filter.read(cx).text(cx).trim().to_ascii_lowercase();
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

        v_flex()
            .w(px(270.))
            .h_full()
            .border_r_1()
            .border_color(cx.theme().colors().border)
            .bg(cx.theme().colors().panel_background)
            .p_3()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .child(Icon::new(IconName::Server).size(IconSize::Small))
                            .child(
                                Label::new("Frappe Studio")
                                    .size(LabelSize::Large)
                                    .weight(gpui::FontWeight::SEMIBOLD),
                            ),
                    )
                    .child(
                        IconButton::new("dashboard-refresh", IconName::RotateCw)
                            .tooltip(Tooltip::text("Refresh Benches & Health"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.store.update(cx, |store, cx| store.refresh_all(cx));
                            })),
                    ),
            )
            .when_some(health, |rail, report| {
                let missing_required = report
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
                let summary_color = if missing_required == 0 {
                    Color::Success
                } else {
                    Color::Warning
                };
                let summary_text = if missing_required == 0 {
                    format!("{} · Ready", report.environment.label())
                } else {
                    format!(
                        "{} · {missing_required} missing/offline",
                        report.environment.label()
                    )
                };

                rail.child(
                    v_flex()
                        .rounded_md()
                        .border_1()
                        .border_color(cx.theme().colors().border_variant)
                        .bg(cx.theme().colors().surface_background)
                        .p_2()
                        .gap_1()
                        .child(
                            h_flex()
                                .justify_between()
                                .child(
                                    Label::new(summary_text)
                                        .size(LabelSize::XSmall)
                                        .color(summary_color),
                                )
                                .child(
                                    Button::new(
                                        "toggle-health-details",
                                        if self.show_health_details {
                                            "Hide"
                                        } else {
                                            "Checks"
                                        },
                                    )
                                    .style(ButtonStyle::Subtle)
                                    .size(ButtonSize::Compact)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.show_health_details = !this.show_health_details;
                                        cx.notify();
                                    })),
                                ),
                        )
                        .when(self.show_health_details, |box_el| {
                            box_el.children(report.items.iter().map(|item| {
                                let (icon, color) = match item.status {
                                    HealthItemStatus::Ok => (IconName::Check, Color::Success),
                                    HealthItemStatus::Warning => {
                                        (IconName::Warning, Color::Warning)
                                    }
                                    HealthItemStatus::Missing | HealthItemStatus::Offline => {
                                        (IconName::XCircle, Color::Error)
                                    }
                                };
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        h_flex()
                                            .gap_1()
                                            .child(
                                                Icon::new(icon)
                                                    .size(IconSize::XSmall)
                                                    .color(color),
                                            )
                                            .child(
                                                Label::new(item.label.clone())
                                                    .size(LabelSize::XSmall),
                                            ),
                                    )
                                    .when_some(item.guidance.clone(), |row, guidance| {
                                        row.child(
                                            Label::new(guidance)
                                                .size(LabelSize::XSmall)
                                                .color(Color::Muted),
                                        )
                                    })
                            }))
                        }),
                )
            })
            .child(self.inputs.bench_filter.clone())
            .child(
                div()
                    .id("dashboard-bench-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(if is_loading && benches.is_empty() {
                        v_flex()
                            .p_2()
                            .child(Label::new("Discovering benches…").color(Color::Muted))
                    } else if benches.is_empty() {
                        v_flex().p_2().child(
                            Label::new("No matching benches.")
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        )
                    } else {
                        v_flex().gap_1().children(benches.iter().map(|bench| {
                            let is_selected = selected_path.as_ref().is_some_and(|selected| {
                                selected == &bench.realpath || selected == &bench.path
                            });
                            let bench_path = bench.realpath.clone();
                            let port_text = bench
                                .ports
                                .map(|ports| format!(":{}", ports.webserver_port))
                                .unwrap_or_else(|| "no ports".to_string());
                            let branch_text = bench
                                .frappe_branch
                                .clone()
                                .unwrap_or_else(|| "unknown".to_string());

                            v_flex()
                                .id(SharedString::from(format!("rail-bench-{}", bench.name)))
                                .px_2()
                                .py_1p5()
                                .gap_0p5()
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
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.store.update(cx, |store, cx| {
                                        store.select_bench(bench_path.clone(), cx);
                                    });
                                }))
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .child(
                                            Label::new(bench.name.clone())
                                                .weight(gpui::FontWeight::MEDIUM),
                                        )
                                        .child(
                                            Label::new(port_text)
                                                .size(LabelSize::XSmall)
                                                .color(Color::Muted),
                                        ),
                                )
                                .child(
                                    h_flex()
                                        .justify_between()
                                        .child(
                                            Label::new(bench.status.label())
                                                .size(LabelSize::XSmall)
                                                .color(status_color(bench.status)),
                                        )
                                        .child(
                                            Label::new(branch_text)
                                                .size(LabelSize::XSmall)
                                                .color(Color::Muted),
                                        ),
                                )
                        }))
                    }),
            )
            .child(
                v_flex()
                    .gap_1()
                    .pt_2()
                    .border_t_1()
                    .border_color(cx.theme().colors().border_variant)
                    .child(
                        Button::new("rail-new-bench", "New Bench")
                            .style(ButtonStyle::Filled)
                            .full_width()
                            .start_icon(Icon::new(IconName::Plus).size(IconSize::Small))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_drawer(ActiveDrawer::NewBench, window, cx);
                            })),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .child(
                                Button::new("rail-add-existing", "Add Existing")
                                    .style(ButtonStyle::Subtle)
                                    .size(ButtonSize::Compact)
                                    .start_icon(Icon::new(IconName::Folder).size(IconSize::XSmall))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_drawer(
                                            ActiveDrawer::AddExistingBench,
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new("rail-attach-mcp", "Attach MCP")
                                    .style(ButtonStyle::Subtle)
                                    .size(ButtonSize::Compact)
                                    .tooltip(Tooltip::text(
                                        "Register `frappe-studio-mcp` in Benchpress context_servers for Antigravity and Claude",
                                    ))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.store.update(cx, |store, cx| {
                                            store.register_mcp_server(cx);
                                        });
                                    })),
                            ),
                    ),
            )
    }

    fn render_drawer(&self, bench: Option<&BenchInfo>, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let drawer_frame = |title: &str, body: gpui::Div| {
            v_flex()
                .p_3()
                .gap_2()
                .rounded_md()
                .border_1()
                .border_color(cx.theme().colors().border_focused)
                .bg(cx.theme().colors().elevated_surface_background)
                .child(
                    h_flex()
                        .justify_between()
                        .child(
                            Label::new(title.to_string())
                                .weight(gpui::FontWeight::SEMIBOLD),
                        )
                        .child(
                            Button::new("close-drawer", "Close")
                                .style(ButtonStyle::Subtle)
                                .size(ButtonSize::Compact)
                                .on_click(cx.listener(|this, _, _, cx| this.close_drawer(cx))),
                        ),
                )
                .child(body)
                .into_any_element()
        };

        match &self.active_drawer {
            ActiveDrawer::None => None,
            ActiveDrawer::NewBench => {
                let skip_assets = self.new_bench_skip_assets;
                Some(drawer_frame(
                    "Create New Frappe Bench",
                    v_flex()
                        .gap_2()
                        .child(self.inputs.new_bench_name.clone())
                        .child(self.inputs.new_bench_parent.clone())
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().flex_1().child(self.inputs.new_bench_branch.clone()))
                                .child(div().flex_1().child(self.inputs.new_bench_python.clone()))
                                .child(div().flex_1().child(self.inputs.new_bench_node.clone())),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Checkbox::new(
                                        "new-bench-skip-assets",
                                        if skip_assets {
                                            ToggleState::Selected
                                        } else {
                                            ToggleState::Unselected
                                        },
                                    )
                                    .label("Skip asset build (--skip-assets)")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.new_bench_skip_assets = !this.new_bench_skip_assets;
                                        cx.notify();
                                    })),
                                ),
                        )
                        .child(
                            h_flex().gap_2().child(
                                Button::new("submit-new-bench", "Create Bench")
                                    .style(ButtonStyle::Filled)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        let input = CreateBenchInput {
                                            name: this.inputs.new_bench_name.read(cx).text(cx),
                                            parent_dir: PathBuf::from(
                                                this.inputs.new_bench_parent.read(cx).text(cx).trim(),
                                            ),
                                            branch: this.inputs.new_bench_branch.read(cx).text(cx),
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
                        ),
                ))
            }
            ActiveDrawer::AddExistingBench => Some(drawer_frame(
                "Register Existing Bench",
                v_flex()
                    .gap_2()
                    .child(
                        Label::new("Existing benches are never mutated on registration.")
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                    )
                    .child(self.inputs.existing_bench_path.clone())
                    .child(
                        Button::new("submit-existing-bench", "Add Bench")
                            .style(ButtonStyle::Filled)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let path = this.inputs.existing_bench_path.read(cx).text(cx);
                                this.close_drawer(cx);
                                this.store.update(cx, |store, cx| {
                                    store.add_manual_bench(path, cx);
                                });
                            })),
                    ),
            )),
            ActiveDrawer::DbCredentials => {
                let has_saved = self.store.read(cx).has_saved_db_password;
                Some(drawer_frame(
                    "MariaDB Root Credentials",
                    v_flex()
                        .gap_2()
                        .child(
                            Label::new(if has_saved {
                                "A MariaDB root password is saved in the system keychain. Enter a new one to update it."
                            } else {
                                "Stored securely in your system keychain via Benchpress credentials provider."
                            })
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().flex_1().child(self.inputs.db_username.clone()))
                                .child(div().flex_1().child(self.inputs.db_password.clone())),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    Button::new("save-db-creds", "Save Password")
                                        .style(ButtonStyle::Filled)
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
                                )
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
                                }),
                        ),
                ))
            }
            ActiveDrawer::NewSite => {
                let bench_path = bench?.realpath.clone();
                Some(drawer_frame(
                    "Create New Site",
                    v_flex()
                        .gap_2()
                        .child(
                            Label::new("Use `*.localhost` (e.g. demo.localhost) for zero /etc/hosts setup. developer_mode is enabled automatically.")
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().flex_1().child(self.inputs.site_name.clone()))
                                .child(div().flex_1().child(self.inputs.site_admin_password.clone())),
                        )
                        .child(self.inputs.site_install_apps.clone())
                        .child(
                            Button::new("submit-new-site", "Create Site")
                                .style(ButtonStyle::Filled)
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
                ))
            }
            ActiveDrawer::RestoreSite { site_name } => {
                let bench_path = bench?.realpath.clone();
                let site_name = site_name.clone();
                Some(drawer_frame(
                    &format!("Restore Site: {site_name}"),
                    v_flex()
                        .gap_2()
                        .child(self.inputs.restore_db_path.clone())
                        .child(self.inputs.restore_public_files.clone())
                        .child(self.inputs.restore_private_files.clone())
                        .child(
                            Button::new("submit-restore-site", "Restore Database & Files")
                                .style(ButtonStyle::Filled)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let input = RestoreSiteInput {
                                        site_name: site_name.clone(),
                                        db_backup_path: PathBuf::from(
                                            this.inputs.restore_db_path.read(cx).text(cx).trim(),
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
                                        store.restore_site_action(bench_path.clone(), input, cx);
                                    });
                                })),
                        ),
                ))
            }
            ActiveDrawer::DropSite { site_name } => {
                let bench_path = bench?.realpath.clone();
                let site_name = site_name.clone();
                let backup_before_drop = self.drop_backup_before_drop;
                let confirmed =
                    self.inputs.drop_confirm.read(cx).text(cx).trim() == site_name.as_str();
                Some(drawer_frame(
                    &format!("Drop Site: {site_name}"),
                    v_flex()
                        .gap_2()
                        .child(
                            Label::new(format!(
                                "This permanently deletes site `{site_name}` and its MariaDB database. Type `{site_name}` below to confirm."
                            ))
                            .size(LabelSize::Small)
                            .color(Color::Warning),
                        )
                        .child(self.inputs.drop_confirm.clone())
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
                            Button::new("submit-drop-site", "Drop Site Permanently")
                                .style(ButtonStyle::Filled)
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
                ))
            }
            ActiveDrawer::CreateApp => {
                let bench_path = bench?.realpath.clone();
                let git_repo = self.create_app_git_repo;
                let gh_workflow = self.create_app_github_workflow;
                Some(drawer_frame(
                    "Create Custom Frappe App",
                    v_flex()
                        .gap_2()
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().flex_1().child(self.inputs.app_name.clone()))
                                .child(div().flex_1().child(self.inputs.app_title.clone())),
                        )
                        .child(self.inputs.app_description.clone())
                        .child(
                            h_flex()
                                .gap_2()
                                .child(div().flex_1().child(self.inputs.app_publisher.clone()))
                                .child(div().flex_1().child(self.inputs.app_email.clone()))
                                .child(div().w(px(110.)).child(self.inputs.app_license.clone())),
                        )
                        .child(self.inputs.app_target_site.clone())
                        .child(
                            h_flex()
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
                            Button::new("submit-create-app", "Create App")
                                .style(ButtonStyle::Filled)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let input = CreateAppInput {
                                        app_name: this.inputs.app_name.read(cx).text(cx),
                                        app_title: this.inputs.app_title.read(cx).text(cx),
                                        app_description: this
                                            .inputs
                                            .app_description
                                            .read(cx)
                                            .text(cx),
                                        app_publisher: this.inputs.app_publisher.read(cx).text(cx),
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
                ))
            }
            ActiveDrawer::GetApp => {
                let bench_path = bench?.realpath.clone();
                let default_branch = bench.and_then(|b| b.frappe_branch.clone());
                Some(drawer_frame(
                    "Get Existing App",
                    v_flex()
                        .gap_2()
                        .child(
                            h_flex().flex_wrap().gap_1().children(APP_PRESETS.iter().map(
                                |preset| {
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
                                },
                            )),
                        )
                        .child(self.inputs.get_app_source.clone())
                        .child(self.inputs.get_app_branch.clone())
                        .child(
                            Button::new("submit-get-app", "Fetch App")
                                .style(ButtonStyle::Filled)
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
                ))
            }
        }
    }

    fn render_bench_header(&self, bench: &BenchInfo, cx: &mut Context<Self>) -> impl IntoElement {
        let is_running = bench.status.is_running();
        let bench_path = bench.realpath.clone();
        let bench_for_start = bench.realpath.clone();
        let bench_for_debug = bench.realpath.clone();
        let bench_for_stop = bench.realpath.clone();
        let bench_for_logs = bench.clone();
        let bench_for_migrate = bench.realpath.clone();
        let bench_for_build = bench.realpath.clone();
        let bench_for_cache = bench.realpath.clone();
        let bench_for_debugger = bench.realpath.clone();
        let bench_for_unregister = bench.path.clone();
        let is_manual = bench.source == BenchSource::Manual;

        let version_summary = match (&bench.frappe_branch, &bench.frappe_version) {
            (Some(branch), Some(version)) => format!("Frappe {branch} ({version})"),
            (Some(branch), None) => format!("Frappe {branch}"),
            (None, Some(version)) => format!("Frappe {version}"),
            (None, None) => "Frappe".to_string(),
        };

        v_flex()
            .gap_2()
            .pb_3()
            .border_b_1()
            .border_color(cx.theme().colors().border)
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        Label::new(bench.name.clone())
                                            .size(LabelSize::Large)
                                            .weight(gpui::FontWeight::SEMIBOLD),
                                    )
                                    .child(
                                        Label::new(bench.status.label())
                                            .size(LabelSize::Small)
                                            .color(status_color(bench.status)),
                                    )
                                    .child(
                                        Label::new(version_summary)
                                            .size(LabelSize::Small)
                                            .color(Color::Muted),
                                    ),
                            )
                            .child(
                                Label::new(bench.path.display().to_string())
                                    .size(LabelSize::XSmall)
                                    .color(Color::Muted),
                            ),
                    )
                    .child(
                        h_flex()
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
                                .child(
                                    Button::new("bench-debug-start", "Debug Mode")
                                        .style(ButtonStyle::Subtle)
                                        .start_icon(
                                            Icon::new(IconName::PlayOutlined).size(IconSize::Small),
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
                            .child(
                                Button::new("bench-logs", "Logs")
                                    .style(ButtonStyle::Subtle)
                                    .start_icon(Icon::new(IconName::Terminal).size(IconSize::Small))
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
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        Button::new("bench-migrate", "Migrate")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.active_tab = DashboardTab::Activity;
                                this.store.update(cx, |store, cx| {
                                    store.run_bench_cli_action(
                                        bench_for_migrate.clone(),
                                        "Bench migrate",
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
                                    store.run_bench_cli_action(
                                        bench_for_build.clone(),
                                        "Bench build",
                                        vec!["build".into()],
                                        cx,
                                    );
                                });
                            })),
                    )
                    .child(
                        Button::new("bench-clear-cache", "Clear Cache")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.active_tab = DashboardTab::Activity;
                                this.store.update(cx, |store, cx| {
                                    store.run_bench_cli_action(
                                        bench_for_cache.clone(),
                                        "Bench clear-cache",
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
                            .start_icon(Icon::new(IconName::Settings).size(IconSize::XSmall))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.store.update(cx, |store, cx| {
                                    store.setup_debugger_action(bench_for_debugger.clone(), cx);
                                });
                            })),
                    )
                    .when(is_manual, |bar| {
                        bar.child(
                            Button::new("bench-unregister", "Unregister")
                                .style(ButtonStyle::Subtle)
                                .size(ButtonSize::Compact)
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
                    Label::new(format!("Diagnostic: {diag}"))
                        .size(LabelSize::Small)
                        .color(Color::Warning),
                )
            })
            .when(bench.is_slow_wsl_mount, |header| {
                header.child(
                    Label::new("This bench lives under /mnt/* (Windows filesystem on WSL2). Move benches to ~/frappe-benches inside Linux for 10x faster I/O.")
                        .size(LabelSize::Small)
                        .color(Color::Warning),
                )
            })
            .when(bench_path.as_os_str().is_empty(), |header| header)
    }

    fn render_sites_tab(&self, bench: &BenchInfo, cx: &mut Context<Self>) -> impl IntoElement {
        let has_saved_password = self.store.read(cx).has_saved_db_password;

        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        Label::new(format!("Sites ({})", bench.sites.len()))
                            .weight(gpui::FontWeight::SEMIBOLD),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .child(
                                Button::new(
                                    "sites-db-credentials",
                                    if has_saved_password {
                                        "DB Credentials (Saved)"
                                    } else {
                                        "DB Credentials"
                                    },
                                )
                                .style(ButtonStyle::Subtle)
                                .size(ButtonSize::Compact)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_drawer(ActiveDrawer::DbCredentials, window, cx);
                                })),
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
                    ),
            )
            .child(if bench.sites.is_empty() {
                v_flex()
                    .p_4()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().colors().border_variant)
                    .child(Label::new("No sites in this bench yet.").color(Color::Muted))
            } else {
                let mut cards = Vec::with_capacity(bench.sites.len());
                for site in &bench.sites {
                    cards.push(self.render_site_card(bench, site, cx));
                }
                v_flex().gap_2().children(cards)
            })
    }

    fn render_site_card(
        &self,
        bench: &BenchInfo,
        site: &SiteInfo,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let url = site_browser_url(&site.name, bench.ports);
        let bench_for_open = bench.clone();
        let site_for_open = site.name.clone();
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

        let apps_summary = match site.apps_status {
            SiteAppsStatus::Idle => "Click Load Apps to inspect installed apps".to_string(),
            SiteAppsStatus::Loading => "Loading installed apps…".to_string(),
            SiteAppsStatus::DbOffline => site
                .apps_error
                .clone()
                .unwrap_or_else(|| "MariaDB offline".to_string()),
            SiteAppsStatus::Ok => site
                .installed_apps
                .as_ref()
                .map(|apps| format!("Installed: {}", apps.join(", ")))
                .unwrap_or_else(|| "Installed: none".to_string()),
        };
        let apps_color = match site.apps_status {
            SiteAppsStatus::DbOffline => Color::Warning,
            SiteAppsStatus::Ok => Color::Default,
            SiteAppsStatus::Idle | SiteAppsStatus::Loading => Color::Muted,
        };

        v_flex()
            .p_3()
            .gap_1p5()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().colors().border_variant)
            .bg(cx.theme().colors().surface_background)
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Label::new(site.name.clone())
                                    .weight(gpui::FontWeight::SEMIBOLD),
                            )
                            .child(
                                Label::new(url)
                                    .size(LabelSize::XSmall)
                                    .color(Color::Muted),
                            )
                            .when(site.developer_mode, |row| {
                                row.child(
                                    Label::new("developer_mode")
                                        .size(LabelSize::XSmall)
                                        .color(Color::Success),
                                )
                            }),
                    )
                    .child(
                        Button::new(
                            SharedString::from(format!("site-open-{}", site.name)),
                            "Open",
                        )
                        .style(ButtonStyle::Subtle)
                        .size(ButtonSize::Compact)
                        .start_icon(Icon::new(IconName::ArrowUpRight).size(IconSize::XSmall))
                        .on_click(cx.listener(move |_, _, _, cx| {
                            let target_url = site_browser_url(&site_for_open, bench_for_open.ports);
                            cx.open_url(&target_url);
                        })),
                    ),
            )
            .child(
                Label::new(apps_summary)
                    .size(LabelSize::XSmall)
                    .color(apps_color),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        Button::new(
                            SharedString::from(format!("site-apps-{}", site.name)),
                            "Load Apps",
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
                            SharedString::from(format!("site-migrate-{}", site.name)),
                            "Migrate",
                        )
                        .style(ButtonStyle::Subtle)
                        .size(ButtonSize::Compact)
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
                            SharedString::from(format!("site-drop-{}", site.name)),
                            "Drop",
                        )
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
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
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
            .child({
                let mut cards = Vec::with_capacity(bench.apps.len());
                for app in &bench.apps {
                    cards.push(self.render_app_card(bench, app, cx));
                }
                v_flex().gap_2().children(cards)
            })
    }

    fn render_app_card(
        &self,
        bench: &BenchInfo,
        app: &AppInfo,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let app_folder = app.path.clone();
        let app_name = app.name.clone();
        let bench_path = bench.realpath.clone();
        let is_frappe = app.name == "frappe";
        let installed_sites: Vec<String> = bench
            .sites
            .iter()
            .filter(|site| {
                site.installed_apps
                    .as_ref()
                    .is_some_and(|apps| apps.iter().any(|name| name == &app.name))
            })
            .map(|site| site.name.clone())
            .collect();
        let can_remove = !is_frappe && installed_sites.is_empty();
        let meta = format!(
            "{} · {}{}",
            app.branch.as_deref().unwrap_or("detached"),
            app.version.as_deref().unwrap_or("unversioned"),
            if app.is_in_apps_txt {
                " · in apps.txt"
            } else {
                " · not in apps.txt"
            }
        );

        v_flex()
            .p_3()
            .gap_1p5()
            .rounded_md()
            .border_1()
            .border_color(cx.theme().colors().border_variant)
            .bg(cx.theme().colors().surface_background)
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                Label::new(app.name.clone())
                                    .weight(gpui::FontWeight::SEMIBOLD),
                            )
                            .child(
                                Label::new(meta)
                                    .size(LabelSize::XSmall)
                                    .color(Color::Muted),
                            ),
                    )
                    .child(
                        h_flex()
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
                            .when(!is_frappe, |row| {
                                let bench_remove = bench_path.clone();
                                let app_remove = app_name.clone();
                                row.child(
                                    Button::new(
                                        SharedString::from(format!("app-remove-{}", app.name)),
                                        "Remove",
                                    )
                                    .style(ButtonStyle::Subtle)
                                    .size(ButtonSize::Compact)
                                    .disabled(!can_remove)
                                    .tooltip(Tooltip::text(if can_remove {
                                        "Remove app from bench"
                                    } else {
                                        "Uninstall from all sites before removing"
                                    }))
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
                    ),
            )
            .when(!is_frappe && !bench.sites.is_empty(), |card| {
                card.child(h_flex().flex_wrap().gap_1().children(bench.sites.iter().map(
                    |site| {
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
                    },
                )))
            })
            .into_any_element()
    }

    fn render_config_tab(&self, bench: &BenchInfo, cx: &mut Context<Self>) -> impl IntoElement {
        let bench_for_reassign = bench.realpath.clone();
        let bench_for_node_save = bench.realpath.clone();
        let bench_for_node_clear = bench.realpath.clone();
        let bench_for_debugger = bench.realpath.clone();

        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .p_3()
                    .gap_2()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().colors().border_variant)
                    .bg(cx.theme().colors().surface_background)
                    .child(
                        h_flex()
                            .justify_between()
                            .child(
                                Label::new("Port Allocation & Isolation")
                                    .weight(gpui::FontWeight::SEMIBOLD),
                            )
                            .child(
                                Button::new("config-reassign-ports", "Reassign Ports")
                                    .style(ButtonStyle::Subtle)
                                    .size(ButtonSize::Compact)
                                    .disabled(bench.status.is_running())
                                    .tooltip(Tooltip::text(
                                        "Backs up common_site_config.json and Procfile before assigning a fresh 4-port block",
                                    ))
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
                    .child(match bench.ports {
                        Some(ports) => h_flex().flex_wrap().gap_4().children([
                            port_badge("Webserver", ports.webserver_port),
                            port_badge("SocketIO", ports.socketio_port),
                            port_badge("Redis Queue", ports.redis_queue_port),
                            port_badge("Redis Cache", ports.redis_cache_port),
                        ]),
                        None => h_flex().child(
                            Label::new("Ports are not configured in sites/common_site_config.json.")
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        ),
                    })
                    .child(
                        Label::new(format!(
                            "dns_multitenant: {} · Procfile processes: {}",
                            if bench.dns_multitenant {
                                "enabled"
                            } else {
                                "disabled"
                            },
                            if bench.procfile_processes.is_empty() {
                                "none".to_string()
                            } else {
                                bench.procfile_processes.join(", ")
                            }
                        ))
                        .size(LabelSize::XSmall)
                        .color(Color::Muted),
                    )
                    .when(!bench.port_conflicts.is_empty(), |card| {
                        card.children(bench.port_conflicts.iter().map(|conflict| {
                            Label::new(conflict.clone())
                                .size(LabelSize::Small)
                                .color(Color::Warning)
                        }))
                    }),
            )
            .child(
                v_flex()
                    .p_3()
                    .gap_2()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().colors().border_variant)
                    .bg(cx.theme().colors().surface_background)
                    .child(
                        Label::new("Node.js Runtime Override")
                            .weight(gpui::FontWeight::SEMIBOLD),
                    )
                    .child(
                        Label::new(format!(
                            "Current override: {} · Procfile node: {}",
                            bench
                                .node_version_override
                                .as_deref()
                                .unwrap_or("none (auto)"),
                            bench
                                .node_path
                                .as_ref()
                                .map(|path| path.display().to_string())
                                .unwrap_or_else(|| "system PATH".to_string())
                        ))
                        .size(LabelSize::XSmall)
                        .color(Color::Muted),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(div().flex_1().child(self.inputs.node_override.clone()))
                            .child(
                                Button::new("save-node-override", "Save Override")
                                    .style(ButtonStyle::Filled)
                                    .size(ButtonSize::Compact)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let value = non_empty(
                                            this.inputs.node_override.read(cx).text(cx),
                                        );
                                        this.store.update(cx, |store, cx| {
                                            store.set_node_override(
                                                bench_for_node_save.clone(),
                                                value,
                                                cx,
                                            );
                                        });
                                    })),
                            )
                            .child(
                                Button::new("clear-node-override", "Clear")
                                    .style(ButtonStyle::Subtle)
                                    .size(ButtonSize::Compact)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.inputs.node_override.update(cx, |field, cx| {
                                            field.clear(window, cx);
                                        });
                                        this.store.update(cx, |store, cx| {
                                            store.set_node_override(
                                                bench_for_node_clear.clone(),
                                                None,
                                                cx,
                                            );
                                        });
                                    })),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .p_3()
                    .gap_2()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().colors().border_variant)
                    .bg(cx.theme().colors().surface_background)
                    .child(
                        Label::new("Python Debugger (.zed/debug.json)")
                            .weight(gpui::FontWeight::SEMIBOLD),
                    )
                    .child(
                        Label::new("Generates a Benchpress Debugpy launch profile targeting this bench's env/bin/python and webserver_port. Pair with Debug Mode so bench does not bind the web port.")
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                    )
                    .child(
                        Button::new("config-generate-debug", "Generate .zed/debug.json")
                            .style(ButtonStyle::Filled)
                            .size(ButtonSize::Compact)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.store.update(cx, |store, cx| {
                                    store.setup_debugger_action(bench_for_debugger.clone(), cx);
                                });
                            })),
                    ),
            )
    }

    fn render_activity_tab(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let lines = self.store.read(cx).activity_log.clone();
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        Label::new(format!("Activity Log ({} lines)", lines.len()))
                            .weight(gpui::FontWeight::SEMIBOLD),
                    )
                    .child(
                        Button::new("activity-clear", "Clear")
                            .style(ButtonStyle::Subtle)
                            .size(ButtonSize::Compact)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.store.update(cx, |store, cx| store.clear_activity_log(cx));
                            })),
                    ),
            )
            .child(
                v_flex()
                    .p_3()
                    .gap_0p5()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().colors().border_variant)
                    .bg(cx.theme().colors().editor_background)
                    .child(if lines.is_empty() {
                        v_flex().child(
                            Label::new("No command output yet. Run a bench, site, or app action to inspect live output.")
                                .size(LabelSize::Small)
                                .color(Color::Muted),
                        )
                    } else {
                        v_flex().gap_0p5().children(lines.iter().map(|line| {
                            Label::new(line.clone())
                                .size(LabelSize::XSmall)
                                .color(Color::Default)
                        }))
                    }),
            )
    }
}

fn port_badge(label: &str, port: u16) -> impl IntoElement {
    v_flex()
        .gap_0p5()
        .child(
            Label::new(label.to_string())
                .size(LabelSize::XSmall)
                .color(Color::Muted),
        )
        .child(
            Label::new(port.to_string())
                .size(LabelSize::Default)
                .weight(gpui::FontWeight::MEDIUM),
        )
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

        let tab_button = |id: &'static str, label: &'static str, tab: DashboardTab, cx: &mut Context<Self>| {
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
            .size_full()
            .bg(cx.theme().colors().editor_background)
            .child(self.render_left_rail(cx))
            .child(
                v_flex()
                    .id("frappe-studio-detail")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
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
                                .justify_between()
                                .px_3()
                                .py_2()
                                .rounded_md()
                                .border_1()
                                .border_color(cx.theme().colors().border_variant)
                                .bg(cx.theme().colors().surface_background)
                                .child(Label::new(message).size(LabelSize::Small).color(color))
                                .child(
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
                        pane.child(
                            div()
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
                    .when_some(drawer, |pane, drawer_el| pane.child(drawer_el))
                    .child(match selected_bench {
                        None => v_flex()
                            .p_6()
                            .gap_2()
                            .rounded_md()
                            .border_1()
                            .border_color(cx.theme().colors().border_variant)
                            .child(
                                Label::new("Select or create a Frappe bench")
                                    .size(LabelSize::Large)
                                    .weight(gpui::FontWeight::SEMIBOLD),
                            )
                            .child(
                                Label::new("Use New Bench or Add Existing in the left rail to manage multi-version Frappe benches, sites, apps, isolated ports, and Python debugging.")
                                    .size(LabelSize::Small)
                                    .color(Color::Muted),
                            )
                            .into_any_element(),
                        Some(bench) => v_flex()
                            .gap_3()
                            .child(self.render_bench_header(&bench, cx))
                            .child(
                                h_flex()
                                    .gap_1p5()
                                    .child(tab_button("tab-sites", "Sites", DashboardTab::Sites, cx))
                                    .child(tab_button("tab-apps", "Apps", DashboardTab::Apps, cx))
                                    .child(tab_button(
                                        "tab-config",
                                        "Ports & Config",
                                        DashboardTab::Config,
                                        cx,
                                    ))
                                    .child(tab_button(
                                        "tab-activity",
                                        "Activity",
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
                                    self.render_activity_tab(cx).into_any_element()
                                }
                            })
                            .into_any_element(),
                    }),
            )
    }
}
