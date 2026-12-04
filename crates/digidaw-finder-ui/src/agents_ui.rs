//! Halaman AI Agents: server lokal yang mendengarkan, pemakaian token Claude Code, server MCP,
//! dan proyek dengan konfigurasi agent. Data hanya untuk tampilan (tidak lewat reducer).

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use digidaw_finder_core::Action;
use digidaw_finder_index::{AgentsReport, CancelToken, McpTransport, TokenUsage, agents_report};
use gpui::{AnyElement, ClickEvent, Context, Div, FontWeight, Hsla, div, prelude::*, px};

use crate::format;
use crate::icons::{Icon, icon};
use crate::main_view::MainView;
use crate::theme::{Theme, metric, mono, size};

/// Rentang pemakaian token yang dihitung.
const USAGE_DAYS: u64 = 30;

fn short_path(p: &Path, home: &Path) -> String {
    match p.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".into(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => p.display().to_string(),
    }
}

fn last_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| p.display().to_string())
}

impl MainView {
    pub(crate) fn load_agents_effect(&mut self, cx: &mut Context<Self>) {
        if self.agents_loading {
            return;
        }
        self.agents_loading = true;
        let home = self.state.home.clone();
        let rx = self.services.previews.run(move || {
            let since = SystemTime::now()
                .checked_sub(Duration::from_secs(USAGE_DAYS * 86_400))
                .unwrap_or(SystemTime::UNIX_EPOCH);
            agents_report(&home, since, &CancelToken::new())
        });
        cx.spawn(async move |this, cx| {
            let report = rx.await.ok();
            let _ = this.update(cx, |this, cx| {
                this.agents_loading = false;
                if report.is_some() {
                    this.agents = report;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Satu angka besar dengan labelnya (bagian dari permukaan ringkasan).
    fn figure(
        value: String,
        label: &'static str,
        color: Hsla,
        theme: &Theme,
        mono: &'static str,
    ) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .px_4()
            .py_3()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .font_family(mono)
                    .text_size(px(size::READING - 6.))
                    .line_height(px(size::READING))
                    .text_color(color)
                    .child(value),
            )
            .child(
                div()
                    .text_size(px(size::LABEL))
                    .text_color(theme.text_muted)
                    .child(label),
            )
    }

    fn folder_link(
        &self,
        id: (&'static str, usize),
        path: PathBuf,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let label = short_path(&path, &self.state.home);
        div()
            .id(id)
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .cursor_pointer()
            .text_color(theme.text_secondary)
            .hover(|s| s.text_color(theme.accent))
            .child(label)
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                window.focus(&this.browser_focus);
                this.act(Action::NavigateActive(path.clone()), window, cx);
            }))
    }

    fn chip(text: impl Into<gpui::SharedString>, theme: &Theme) -> Div {
        div()
            .px_1p5()
            .rounded(px(4.))
            .border_1()
            .border_color(theme.border)
            .text_size(px(size::CAPTION))
            .text_color(theme.text_secondary)
            .child(text.into())
    }

    pub(crate) fn render_agents(&self, theme: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let mono = mono(cx);
        let page = self.page(
            "agents",
            "AI Agents",
            "Projects set up for coding agents, the MCP servers they can start, tokens they used, and servers listening on this Mac. Read-only; MCP environment values are never read.",
            theme,
        );
        let Some(r) = &self.agents else {
            return page
                .child(
                    div()
                        .text_color(theme.text_muted)
                        .child("Looking for agent projects, MCP servers, and listening ports…"),
                )
                .into_any_element();
        };
        let AgentsReport {
            projects,
            servers,
            usage,
            ports,
            notes,
        } = r;
        let total_tokens: u64 = usage.iter().map(TokenUsage::total).sum();
        let exposed = ports.iter().filter(|p| !p.is_local_only()).count();

        // Ringkasan: satu permukaan, empat angka, dipisah garis.
        let summary = div()
            .flex()
            .rounded(px(metric::RADIUS_PANEL))
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface)
            .child(Self::figure(
                ports.len().to_string(),
                "Listening servers",
                theme.text,
                theme,
                mono,
            ))
            .child(div().w(px(1.)).bg(theme.border))
            .child(Self::figure(
                format::count(total_tokens),
                "Claude Code tokens, 30 days",
                theme.cool,
                theme,
                mono,
            ))
            .child(div().w(px(1.)).bg(theme.border))
            .child(Self::figure(
                servers.len().to_string(),
                "MCP servers configured",
                theme.text,
                theme,
                mono,
            ))
            .child(div().w(px(1.)).bg(theme.border))
            .child(Self::figure(
                projects.len().to_string(),
                "Projects with agent setup",
                theme.text,
                theme,
                mono,
            ));

        let muted = |t: String| {
            div()
                .text_size(px(size::LABEL))
                .text_color(theme.text_muted)
                .child(t)
        };
        let head = |cols: &[(&'static str, Option<f32>, bool)]| {
            div()
                .flex()
                .gap_3()
                .pb_1()
                .border_b_1()
                .border_color(theme.border)
                .text_size(px(size::CAPTION))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_muted)
                .children(cols.iter().map(|(label, w, right)| {
                    div()
                        .map(|d| match w {
                            Some(w) => d.w(px(*w)).flex_none(),
                            None => d.flex_1().min_w_0(),
                        })
                        .when(*right, |d| d.flex().justify_end())
                        .child(*label)
                }))
        };

        // Server lokal ------------------------------------------------------------------------
        let mut servers_panel = Self::panel_with(
            theme,
            "Listening servers",
            Some(if exposed > 0 {
                format!("{exposed} reachable from other devices")
            } else {
                "All local to this Mac".to_string()
            }),
        );
        if ports.is_empty() {
            servers_panel =
                servers_panel.child(muted("Nothing is listening on a TCP port.".into()));
        } else {
            servers_panel = servers_panel.child(head(&[
                ("Port", Some(64.), false),
                ("Process", Some(140.), false),
                ("Folder", None, false),
                ("Reachable from", Some(150.), false),
            ]));
        }
        for (ix, p) in ports.iter().enumerate() {
            let local = p.is_local_only();
            servers_panel = servers_panel.child(
                div()
                    .h(px(metric::ROW))
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .w(px(64.))
                            .flex_none()
                            .font_family(mono)
                            .text_color(theme.cool)
                            .child(p.port.to_string()),
                    )
                    .child(
                        div()
                            .w(px(140.))
                            .flex_none()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(p.command.clone()),
                    )
                    .child(
                        div().flex_1().min_w_0().child(match &p.cwd {
                            Some(cwd) => self
                                .folder_link(("port-dir", ix), cwd.clone(), theme, cx)
                                .into_any_element(),
                            None => div()
                                .text_color(theme.text_muted)
                                .child("App or system service")
                                .into_any_element(),
                        }),
                    )
                    .child(
                        div()
                            .w(px(150.))
                            .flex_none()
                            .text_size(px(size::LABEL))
                            .text_color(if local {
                                theme.text_muted
                            } else {
                                theme.danger
                            })
                            .child(if local {
                                "This Mac only".to_string()
                            } else {
                                format!("Any network ({})", p.address)
                            }),
                    ),
            );
        }

        // Pemakaian token ---------------------------------------------------------------------
        let mut usage_panel = Self::panel_with(
            theme,
            "Claude Code token usage",
            Some(format!("Sessions active in the last {USAGE_DAYS} days")),
        );
        if usage.is_empty() {
            usage_panel = usage_panel.child(muted(
                "No Claude Code sessions recorded on this Mac in that time.".into(),
            ));
        } else {
            usage_panel = usage_panel.child(head(&[
                ("Project", None, false),
                ("Sessions", Some(70.), true),
                ("Input", Some(80.), true),
                ("Output", Some(80.), true),
                ("Cache read", Some(90.), true),
                ("Cache write", Some(90.), true),
            ]));
        }
        let max = usage.first().map_or(1, TokenUsage::total).max(1);
        for (ix, u) in usage.iter().enumerate() {
            let num = |n: u64, w: f32| {
                div()
                    .w(px(w))
                    .flex_none()
                    .flex()
                    .justify_end()
                    .font_family(mono)
                    .text_size(px(size::LABEL))
                    .text_color(theme.text_secondary)
                    .child(format::count(n))
            };
            usage_panel = usage_panel.child(
                div()
                    .py_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(div().flex_1().min_w_0().child(self.folder_link(
                                ("usage-dir", ix),
                                u.project.clone(),
                                theme,
                                cx,
                            )))
                            .child(
                                div()
                                    .w(px(70.))
                                    .flex_none()
                                    .flex()
                                    .justify_end()
                                    .font_family(mono)
                                    .text_size(px(size::LABEL))
                                    .text_color(theme.text_muted)
                                    .child(u.sessions.to_string()),
                            )
                            .child(num(u.input, 80.))
                            .child(num(u.output, 80.))
                            .child(num(u.cache_read, 90.))
                            .child(num(u.cache_write, 90.)),
                    )
                    .child(Self::bar(u.total() as f32 / max as f32, theme.cool, theme)),
            );
        }

        // Server MCP --------------------------------------------------------------------------
        let mut mcp_panel = Self::panel_with(
            theme,
            "MCP servers",
            Some("Claude Code, Claude Desktop, Cursor, Windsurf, VS Code, and project files"),
        );
        if servers.is_empty() {
            mcp_panel = mcp_panel.child(muted(
                "None configured. Servers added with `claude mcp add` or a project .mcp.json appear here.".into(),
            ));
        }
        for (ix, s) in servers.iter().enumerate() {
            let target = match &s.transport {
                McpTransport::Stdio { command, args } => {
                    let mut t = command.clone();
                    for a in args {
                        t.push(' ');
                        t.push_str(a);
                    }
                    t
                }
                McpTransport::Remote { url } => url.clone(),
            };
            let scope = match &s.project {
                Some(p) => format!("{}, in {}", s.client, last_name(p)),
                None => format!("{}, all projects", s.client),
            };
            mcp_panel = mcp_panel.child(
                div()
                    .id(("mcp", ix))
                    .py_1()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .when(s.disabled, |d| d.opacity(0.5))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon(
                                if matches!(s.transport, McpTransport::Remote { .. }) {
                                    Icon::Broadcast
                                } else {
                                    Icon::Terminal
                                },
                                13.,
                                theme.text_muted,
                            ))
                            .child(div().font_weight(FontWeight::MEDIUM).child(s.name.clone()))
                            .child(muted(scope))
                            .when(s.disabled, |d| d.child(Self::chip("Disabled", theme)))
                            .children(s.env_keys.iter().map(|k| Self::chip(k.clone(), theme))),
                    )
                    .child(
                        div()
                            .pl(px(21.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .font_family(mono)
                            .text_size(px(size::LABEL))
                            .text_color(theme.text_secondary)
                            .child(target),
                    ),
            );
        }

        // Proyek ------------------------------------------------------------------------------
        let mut projects_panel = Self::panel_with(
            theme,
            "Projects with agent setup",
            Some("CLAUDE.md, AGENTS.md, .mcp.json, Cursor, Copilot, Gemini, Codex"),
        );
        if projects.is_empty() {
            projects_panel = projects_panel.child(muted(
                "No project in your home folder has agent configuration yet.".into(),
            ));
        }
        for (ix, p) in projects.iter().enumerate() {
            projects_panel = projects_panel.child(
                div()
                    .h(px(metric::ROW + 2.))
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(icon(Icon::Folder, metric::ICON, theme.text_muted))
                    .child(div().flex_1().min_w_0().child(self.folder_link(
                        ("agent-proj", ix),
                        p.path.clone(),
                        theme,
                        cx,
                    )))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .gap_1()
                            .children(p.tools.iter().map(|t| Self::chip(*t, theme))),
                    ),
            );
        }

        page.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(self.link_button("agents-refresh", "Refresh", theme, Action::ShowAgents, cx))
                .when(self.agents_loading, |d| {
                    d.child(muted("Refreshing…".into()))
                })
                .children(notes.iter().map(|n| muted(n.clone()))),
        )
        .child(summary)
        .child(servers_panel)
        .child(usage_panel)
        .child(mcp_panel)
        .child(projects_panel)
        .into_any_element()
    }
}
