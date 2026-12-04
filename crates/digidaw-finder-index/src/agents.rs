//! AI agents: proyek dengan konfigurasi agent/MCP, server MCP yang terkonfigurasi, pemakaian
//! token yang tercatat lokal (Claude Code), dan server lokal yang sedang mendengarkan port.
//!
//! Semua hanya membaca. Nilai `env` server MCP tidak pernah disimpan (sering berisi API key);
//! hanya nama variabelnya.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use ignore::{WalkBuilder, WalkState};
use parking_lot::Mutex;
use serde_json::Value;

use crate::cancel::CancelToken;

// ---- Proyek dengan konfigurasi agent ------------------------------------------------------------

/// Penanda konfigurasi agent yang dikenali di folder proyek: (path relatif, label).
pub const AGENT_MARKERS: &[(&str, &str)] = &[
    ("CLAUDE.md", "Claude Code"),
    (".claude", "Claude Code"),
    (".mcp.json", "MCP"),
    ("AGENTS.md", "AGENTS.md"),
    (".cursor", "Cursor"),
    (".cursorrules", "Cursor"),
    (".windsurfrules", "Windsurf"),
    (".github/copilot-instructions.md", "Copilot"),
    ("GEMINI.md", "Gemini"),
    (".codex", "Codex"),
    (".vscode/mcp.json", "MCP"),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentProject {
    pub path: PathBuf,
    /// Label tool yang terdeteksi, unik dan berurutan.
    pub tools: Vec<&'static str>,
    /// Penanda yang ditemukan (path relatif).
    pub markers: Vec<&'static str>,
}

/// Penanda di satu folder (tanpa menelusuri ke dalam).
pub fn agent_markers(dir: &Path) -> AgentProject {
    let mut tools = Vec::new();
    let mut markers = Vec::new();
    for (rel, tool) in AGENT_MARKERS {
        if dir.join(rel).exists() {
            markers.push(*rel);
            if !tools.contains(tool) {
                tools.push(*tool);
            }
        }
    }
    AgentProject {
        path: dir.to_path_buf(),
        tools,
        markers,
    }
}

/// Folder di bawah `home` (maks. kedalaman 5, tanpa `~/Library` dan folder tersembunyi) yang
/// punya konfigurasi agent. Folder Home sendiri tidak dihitung sebagai proyek.
pub fn find_agent_projects(home: &Path, cancel: &CancelToken) -> Vec<AgentProject> {
    let found = Mutex::new(Vec::new());
    let lib = home.join("Library");
    let home_buf = home.to_path_buf();
    WalkBuilder::new(home)
        .hidden(true)
        .git_ignore(true)
        .follow_links(false)
        .max_depth(Some(5))
        .filter_entry(move |e| {
            let name = e.file_name().to_string_lossy();
            !e.path().starts_with(&lib)
                && !matches!(name.as_ref(), "node_modules" | "target" | "vendor" | "dist")
        })
        .build_parallel()
        .run(|| {
            let found = &found;
            let home = home_buf.clone();
            Box::new(move |res| {
                if cancel.is_cancelled() {
                    return WalkState::Quit;
                }
                let Ok(e) = res else {
                    return WalkState::Continue;
                };
                if !e.file_type().is_some_and(|t| t.is_dir()) || e.path() == home {
                    return WalkState::Continue;
                }
                let p = agent_markers(e.path());
                if !p.markers.is_empty() {
                    found.lock().push(p);
                }
                WalkState::Continue
            })
        });
    let mut out = found.into_inner();
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

// ---- Server MCP ------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpTransport {
    Stdio { command: String, args: Vec<String> },
    Remote { url: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServer {
    pub name: String,
    pub transport: McpTransport,
    /// Nama variabel lingkungan yang diset (nilainya sengaja tidak dibaca).
    pub env_keys: Vec<String>,
    /// File konfigurasi asal.
    pub source: PathBuf,
    /// Aplikasi pemilik konfigurasi ("Claude Code", "Cursor", …).
    pub client: &'static str,
    /// `None` = berlaku global; `Some` = hanya untuk proyek ini.
    pub project: Option<PathBuf>,
    pub disabled: bool,
}

/// Baca objek `mcpServers` (atau `servers` untuk VS Code). Entri yang tidak dikenali dilewati.
pub fn parse_mcp_servers(
    servers: &Value,
    source: &Path,
    client: &'static str,
    project: Option<&Path>,
) -> Vec<McpServer> {
    let Some(map) = servers.as_object() else {
        return Vec::new();
    };
    let mut out: Vec<McpServer> = map
        .iter()
        .filter_map(|(name, v)| {
            let transport = if let Some(url) = v["url"].as_str().or(v["serverUrl"].as_str()) {
                McpTransport::Remote { url: url.into() }
            } else {
                let command = v["command"].as_str()?.to_string();
                let args = v["args"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|x| x.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default();
                McpTransport::Stdio { command, args }
            };
            let mut env_keys: Vec<String> = v["env"]
                .as_object()
                .map(|e| e.keys().cloned().collect())
                .unwrap_or_default();
            env_keys.sort();
            Some(McpServer {
                name: name.clone(),
                transport,
                env_keys,
                source: source.to_path_buf(),
                client,
                project: project.map(Path::to_path_buf),
                disabled: v["disabled"].as_bool().unwrap_or(false),
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn read_json(path: &Path) -> Option<Value> {
    // Config besar (mis. ~/.claude.json) tetap dibaca utuh, tapi dibatasi agar aman.
    const LIMIT: u64 = 32 * 1024 * 1024;
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > LIMIT {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Server MCP dari konfigurasi klien yang dikenal, plus `.mcp.json` di proyek-proyek `projects`.
pub fn mcp_servers(home: &Path, projects: &[AgentProject]) -> Vec<McpServer> {
    let mut out = Vec::new();
    let app_support = home.join("Library/Application Support");

    // Claude Code: global + per proyek di ~/.claude.json.
    let claude = home.join(".claude.json");
    if let Some(v) = read_json(&claude) {
        out.extend(parse_mcp_servers(
            &v["mcpServers"],
            &claude,
            "Claude Code",
            None,
        ));
        if let Some(projects) = v["projects"].as_object() {
            for (path, p) in projects {
                out.extend(parse_mcp_servers(
                    &p["mcpServers"],
                    &claude,
                    "Claude Code",
                    Some(Path::new(path)),
                ));
            }
        }
    }
    let globals: [(PathBuf, &'static str, &str); 4] = [
        (
            app_support.join("Claude/claude_desktop_config.json"),
            "Claude Desktop",
            "mcpServers",
        ),
        (home.join(".cursor/mcp.json"), "Cursor", "mcpServers"),
        (
            home.join(".codeium/windsurf/mcp_config.json"),
            "Windsurf",
            "mcpServers",
        ),
        (app_support.join("Code/User/mcp.json"), "VS Code", "servers"),
    ];
    for (path, client, key) in globals {
        if let Some(v) = read_json(&path) {
            out.extend(parse_mcp_servers(&v[key], &path, client, None));
        }
    }
    // Konfigurasi di proyek.
    for p in projects {
        for (rel, client, key) in [
            (".mcp.json", "Project", "mcpServers"),
            (".cursor/mcp.json", "Cursor", "mcpServers"),
            (".vscode/mcp.json", "VS Code", "servers"),
        ] {
            let path = p.path.join(rel);
            if let Some(v) = read_json(&path) {
                out.extend(parse_mcp_servers(&v[key], &path, client, Some(&p.path)));
            }
        }
    }
    out
}

// ---- Pemakaian token (Claude Code) -----------------------------------------------------------

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TokenUsage {
    /// Folder kerja sesi (`cwd`), atau nama folder transkrip jika tidak tercatat.
    pub project: PathBuf,
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub sessions: usize,
    pub responses: usize,
    /// Waktu perubahan terakhir file transkrip proyek ini.
    pub last_active: Option<SystemTime>,
}

impl TokenUsage {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }
}

/// Tambahkan pemakaian dari satu baris JSONL transkrip. `seen` mencegah satu respons dihitung
/// berkali-kali (satu respons bisa ditulis di beberapa baris). Mengembalikan `cwd` baris itu.
fn add_usage_line(line: &str, seen: &mut HashSet<String>, u: &mut TokenUsage) -> Option<String> {
    // Saring cepat sebelum parse JSON penuh.
    if !line.contains("\"usage\"") {
        return None;
    }
    let v: Value = serde_json::from_str(line).ok()?;
    if v["type"] != "assistant" {
        return None;
    }
    let msg = &v["message"];
    let usage = &msg["usage"];
    if !usage.is_object() {
        return None;
    }
    let id = msg["id"]
        .as_str()
        .or(v["requestId"].as_str())
        .or(v["uuid"].as_str())
        .unwrap_or_default()
        .to_string();
    if !id.is_empty() && !seen.insert(id) {
        return v["cwd"].as_str().map(String::from);
    }
    let n = |k: &str| usage[k].as_u64().unwrap_or(0);
    u.input += n("input_tokens");
    u.output += n("output_tokens");
    u.cache_read += n("cache_read_input_tokens");
    u.cache_write += n("cache_creation_input_tokens");
    u.responses += 1;
    v["cwd"].as_str().map(String::from)
}

/// Pemakaian token per proyek dari transkrip Claude Code (`~/.claude/projects/*/*.jsonl`) yang
/// diubah sejak `since`. Hanya angka yang dibaca; isi percakapan tidak disimpan.
pub fn claude_code_usage(home: &Path, since: SystemTime, cancel: &CancelToken) -> Vec<TokenUsage> {
    let root = home.join(".claude/projects");
    let Ok(dirs) = std::fs::read_dir(&root) else {
        return Vec::new();
    };
    let mut by_project: BTreeMap<PathBuf, TokenUsage> = BTreeMap::new();
    for dir in dirs.flatten() {
        if cancel.is_cancelled() {
            break;
        }
        let Ok(files) = std::fs::read_dir(dir.path()) else {
            continue;
        };
        for f in files.flatten() {
            let path = f.path();
            if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
                continue;
            }
            let Ok(modified) = f.metadata().and_then(|m| m.modified()) else {
                continue;
            };
            if modified < since {
                continue;
            }
            let Ok(file) = std::fs::File::open(&path) else {
                continue;
            };
            let mut u = TokenUsage::default();
            let mut seen = HashSet::new();
            let mut cwd = None;
            for line in BufReader::new(file).lines().map_while(Result::ok) {
                if let Some(c) = add_usage_line(&line, &mut seen, &mut u) {
                    cwd.get_or_insert(c);
                }
            }
            if u.responses == 0 {
                continue;
            }
            let project = cwd
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(dir.file_name()));
            let e = by_project
                .entry(project.clone())
                .or_insert_with(|| TokenUsage {
                    project,
                    ..TokenUsage::default()
                });
            e.input += u.input;
            e.output += u.output;
            e.cache_read += u.cache_read;
            e.cache_write += u.cache_write;
            e.responses += u.responses;
            e.sessions += 1;
            e.last_active = e.last_active.max(Some(modified));
        }
    }
    let mut out: Vec<TokenUsage> = by_project.into_values().collect();
    out.sort_by_key(|u| std::cmp::Reverse(u.total()));
    out
}

// ---- Server lokal yang mendengarkan ----------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListeningPort {
    pub port: u16,
    /// Alamat bind, mis. `127.0.0.1`, `*`, `[::1]`.
    pub address: String,
    pub pid: u32,
    pub command: String,
    /// Folder kerja proses (jika bisa dibaca).
    pub cwd: Option<PathBuf>,
}

impl ListeningPort {
    /// Hanya bisa dijangkau dari Mac ini.
    pub fn is_local_only(&self) -> bool {
        matches!(self.address.as_str(), "127.0.0.1" | "[::1]" | "localhost")
    }
}

/// Parse keluaran `lsof -nP -iTCP -sTCP:LISTEN -F pcn` (format field: `p<pid>`, `c<command>`,
/// `n<alamat:port>`). Duplikat (IPv4 + IPv6 untuk port yang sama) digabung.
pub fn parse_lsof_listen(out: &str) -> Vec<ListeningPort> {
    let mut ports: Vec<ListeningPort> = Vec::new();
    let (mut pid, mut cmd) = (0u32, String::new());
    for line in out.lines() {
        let (tag, rest) = line.split_at(line.len().min(1));
        match tag {
            "p" => pid = rest.parse().unwrap_or(0),
            "c" => cmd = rest.to_string(),
            "n" => {
                let Some(i) = rest.rfind(':') else { continue };
                let Ok(port) = rest[i + 1..].parse::<u16>() else {
                    continue;
                };
                let address = rest[..i].to_string();
                let dup = ports.iter_mut().find(|p| p.pid == pid && p.port == port);
                match dup {
                    // Lebih luas menang: `*` di atas alamat loopback.
                    Some(p) if address == "*" => p.address = address,
                    Some(_) => {}
                    None => ports.push(ListeningPort {
                        port,
                        address,
                        pid,
                        command: cmd.clone(),
                        cwd: None,
                    }),
                }
            }
            _ => {}
        }
    }
    ports.sort_by_key(|p| (p.port, p.pid));
    ports
}

/// Parse keluaran `lsof -a -d cwd -p <pids> -F pn` menjadi pid → folder kerja.
pub fn parse_lsof_cwd(out: &str) -> HashMap<u32, PathBuf> {
    let mut map = HashMap::new();
    let mut pid = 0u32;
    for line in out.lines() {
        let (tag, rest) = line.split_at(line.len().min(1));
        match tag {
            "p" => pid = rest.parse().unwrap_or(0),
            "n" if pid != 0 => {
                map.insert(pid, PathBuf::from(rest));
            }
            _ => {}
        }
    }
    map
}

const LSOF: &str = "/usr/sbin/lsof";
const LSOF_TIMEOUT: Duration = Duration::from_secs(5);

fn run_lsof(args: &[&str]) -> Result<String, String> {
    let mut child = Command::new(LSOF)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("could not run lsof: {e}"))?;
    let mut stdout = child.stdout.take().ok_or("no output")?;
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        s
    });
    let deadline = Instant::now() + LSOF_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("lsof timed out".into());
            }
        }
    }
    // lsof keluar dengan status 1 jika tidak ada yang cocok; keluarannya tetap valid.
    reader
        .join()
        .map_err(|_| "could not read lsof output".into())
}

/// Port TCP yang sedang didengarkan oleh proses milik pengguna ini, dengan folder kerjanya.
pub fn listening_ports() -> Result<Vec<ListeningPort>, String> {
    let mut ports = parse_lsof_listen(&run_lsof(&["-nP", "-iTCP", "-sTCP:LISTEN", "-F", "pcn"])?);
    let pids: Vec<String> = ports
        .iter()
        .map(|p| p.pid.to_string())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    if !pids.is_empty() {
        let list = pids.join(",");
        if let Ok(out) = run_lsof(&["-a", "-d", "cwd", "-p", &list, "-F", "pn"]) {
            let cwd = parse_lsof_cwd(&out);
            for p in &mut ports {
                // "/" berarti proses sistem/daemon, bukan proyek.
                p.cwd = cwd.get(&p.pid).filter(|c| c.as_os_str() != "/").cloned();
            }
        }
    }
    // Server proyek (punya folder kerja) lebih dulu, lalu layanan aplikasi/sistem.
    ports.sort_by_key(|p| (p.cwd.is_none(), p.port));
    Ok(ports)
}

// ---- Laporan lengkap -----------------------------------------------------------------------

#[derive(Debug, Clone, Default)]
pub struct AgentsReport {
    pub projects: Vec<AgentProject>,
    pub servers: Vec<McpServer>,
    pub usage: Vec<TokenUsage>,
    pub ports: Vec<ListeningPort>,
    /// Pesan untuk bagian yang gagal dibaca (ditampilkan apa adanya).
    pub notes: Vec<String>,
}

pub fn agents_report(home: &Path, usage_since: SystemTime, cancel: &CancelToken) -> AgentsReport {
    let projects = find_agent_projects(home, cancel);
    let servers = mcp_servers(home, &projects);
    let usage = claude_code_usage(home, usage_since, cancel);
    let mut notes = Vec::new();
    let ports = listening_ports().unwrap_or_else(|e| {
        notes.push(e);
        Vec::new()
    });
    AgentsReport {
        projects,
        servers,
        usage,
        ports,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn detects_agent_projects_and_skips_library() {
        let tmp = tempfile::tempdir().unwrap();
        let h = tmp.path();
        fs::create_dir_all(h.join("code/app/.claude")).unwrap();
        fs::write(h.join("code/app/CLAUDE.md"), "x").unwrap();
        fs::write(h.join("code/app/.mcp.json"), "{}").unwrap();
        fs::create_dir_all(h.join("code/web/.github")).unwrap();
        fs::write(h.join("code/web/.github/copilot-instructions.md"), "x").unwrap();
        fs::write(h.join("code/web/AGENTS.md"), "x").unwrap();
        fs::create_dir_all(h.join("code/plain")).unwrap();
        fs::create_dir_all(h.join("Library/Thing")).unwrap();
        fs::write(h.join("Library/Thing/CLAUDE.md"), "x").unwrap();
        // node_modules dilewati.
        fs::create_dir_all(h.join("code/web/node_modules/pkg")).unwrap();
        fs::write(h.join("code/web/node_modules/pkg/AGENTS.md"), "x").unwrap();

        let found = find_agent_projects(h, &CancelToken::new());
        let names: Vec<_> = found
            .iter()
            .map(|p| p.path.strip_prefix(h).unwrap().to_path_buf())
            .collect();
        assert_eq!(
            names,
            [PathBuf::from("code/app"), PathBuf::from("code/web")]
        );
        assert_eq!(found[0].tools, ["Claude Code", "MCP"]);
        assert_eq!(found[1].tools, ["AGENTS.md", "Copilot"]);
    }

    #[test]
    fn parses_mcp_servers_without_env_values() {
        let v: Value = serde_json::from_str(
            r#"{"mcpServers":{
                "fs":{"command":"npx","args":["-y","@mcp/fs","/tmp"],"env":{"TOKEN":"secret-value","A":"b"}},
                "web":{"type":"http","url":"https://mcp.example.com/sse"},
                "old":{"command":"node","disabled":true},
                "broken":{"args":["x"]}
            }}"#,
        )
        .unwrap();
        let s = parse_mcp_servers(&v["mcpServers"], Path::new("/c.json"), "Cursor", None);
        assert_eq!(s.len(), 3, "entry without command or url is skipped");
        let fs_ = s.iter().find(|x| x.name == "fs").unwrap();
        assert_eq!(
            fs_.transport,
            McpTransport::Stdio {
                command: "npx".into(),
                args: vec!["-y".into(), "@mcp/fs".into(), "/tmp".into()]
            }
        );
        assert_eq!(fs_.env_keys, ["A", "TOKEN"]);
        assert!(
            !format!("{s:?}").contains("secret-value"),
            "env values never kept"
        );
        assert!(s.iter().any(|x| x.name == "old" && x.disabled));
        assert!(matches!(
            &s.iter().find(|x| x.name == "web").unwrap().transport,
            McpTransport::Remote { url } if url.ends_with("/sse")
        ));
    }

    #[test]
    fn reads_claude_code_and_project_configs() {
        let tmp = tempfile::tempdir().unwrap();
        let h = tmp.path();
        let proj = h.join("code/app");
        fs::create_dir_all(&proj).unwrap();
        // Escape backslash agar key path valid di JSON (pemisah Windows).
        let proj_key = proj.display().to_string().replace('\\', "\\\\");
        fs::write(
            h.join(".claude.json"),
            format!(
                r#"{{"mcpServers":{{"g":{{"command":"a"}}}},
                   "projects":{{"{}":{{"mcpServers":{{"p":{{"command":"b"}}}}}}}}}}"#,
                proj_key
            ),
        )
        .unwrap();
        fs::write(
            proj.join(".mcp.json"),
            r#"{"mcpServers":{"local":{"command":"c"}}}"#,
        )
        .unwrap();
        let projects = vec![agent_markers(&proj)];
        let s = mcp_servers(h, &projects);
        let summary: Vec<_> = s
            .iter()
            .map(|x| (x.name.as_str(), x.client, x.project.is_some()))
            .collect();
        assert_eq!(
            summary,
            [
                ("g", "Claude Code", false),
                ("p", "Claude Code", true),
                ("local", "Project", true)
            ]
        );
        // File rusak tidak membuat laporan gagal.
        fs::write(h.join(".claude.json"), "{not json").unwrap();
        assert_eq!(mcp_servers(h, &projects).len(), 1);
    }

    #[test]
    fn sums_claude_code_usage_once_per_response() {
        let tmp = tempfile::tempdir().unwrap();
        let h = tmp.path();
        let dir = h.join(".claude/projects/-Users-me-app");
        fs::create_dir_all(&dir).unwrap();
        let line = |id: &str, input: u64, output: u64| {
            format!(
                r#"{{"type":"assistant","cwd":"/Users/me/app","message":{{"id":"{id}","usage":{{"input_tokens":{input},"output_tokens":{output},"cache_read_input_tokens":5,"cache_creation_input_tokens":1}}}}}}"#
            )
        };
        let session = [
            r#"{"type":"user","cwd":"/Users/me/app","message":{"content":"hi"}}"#.to_string(),
            line("m1", 10, 20),
            line("m1", 10, 20), // respons yang sama ditulis dua kali
            line("m2", 1, 2),
            "not json".to_string(),
        ]
        .join("\n");
        fs::write(dir.join("a.jsonl"), &session).unwrap();
        fs::write(dir.join("b.jsonl"), line("m3", 100, 0)).unwrap();
        fs::write(dir.join("notes.txt"), line("x", 999, 999)).unwrap();

        let u = claude_code_usage(h, SystemTime::UNIX_EPOCH, &CancelToken::new());
        assert_eq!(u.len(), 1);
        let u = &u[0];
        assert_eq!(u.project, PathBuf::from("/Users/me/app"));
        assert_eq!((u.input, u.output), (111, 22));
        assert_eq!((u.cache_read, u.cache_write), (15, 3));
        assert_eq!((u.sessions, u.responses), (2, 3));
        assert_eq!(u.total(), 151);

        // File lebih lama dari `since` diabaikan.
        let future = SystemTime::now() + Duration::from_secs(3600);
        assert!(claude_code_usage(h, future, &CancelToken::new()).is_empty());
    }

    #[test]
    fn parses_lsof_output() {
        let out = "p501\ncnode\nn127.0.0.1:3000\nn[::1]:3000\np777\ncpostgres\nn*:5432\nn[::1]:5432\np900\ncweird\nnnoport\n";
        let p = parse_lsof_listen(out);
        assert_eq!(p.len(), 2);
        assert_eq!(
            (p[0].port, p[0].pid, p[0].command.as_str()),
            (3000, 501, "node")
        );
        assert!(p[0].is_local_only());
        assert_eq!(p[1].address, "*");
        assert!(!p[1].is_local_only());

        let cwd = parse_lsof_cwd("p501\nfcwd\nn/Users/me/app\np777\nfcwd\nn/\n");
        assert_eq!(cwd[&501], PathBuf::from("/Users/me/app"));
        assert_eq!(cwd[&777], PathBuf::from("/"));
    }

    /// Membaca Mac ini (hanya angka dan nama): `cargo test -p digidaw-finder-index --release live_agents -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_agents_report() {
        let home = std::env::home_dir().unwrap();
        let t = Instant::now();
        let since = SystemTime::now() - Duration::from_secs(30 * 86_400);
        let r = agents_report(&home, since, &CancelToken::new());
        eprintln!("took {:?}", t.elapsed());
        eprintln!("projects: {}", r.projects.len());
        eprintln!("mcp servers: {}", r.servers.len());
        eprintln!(
            "usage: {} projects, {} tokens",
            r.usage.len(),
            r.usage.iter().map(TokenUsage::total).sum::<u64>()
        );
        for p in &r.ports {
            eprintln!("  port {} {} {} {:?}", p.port, p.address, p.command, p.cwd);
        }
        eprintln!("notes: {:?}", r.notes);
    }
}
