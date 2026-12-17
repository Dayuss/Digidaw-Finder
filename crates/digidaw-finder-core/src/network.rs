//! Alamat server jaringan (SMB/AFP/NFS): parse, normalisasi, dan pencocokan ke mount.
//! Murni string; tanpa I/O. Kata sandi tidak pernah disimpan: OS yang menanyakannya.

use serde::{Deserialize, Serialize};

/// Server favorit di sidebar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Server {
    pub name: String,
    pub url: String,
}

/// Jumlah server terakhir yang diingat.
pub const MAX_RECENT_SERVERS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerAddr {
    pub scheme: String,
    /// Nama host atau IP (IPv6 tanpa kurung).
    pub host: String,
    pub port: Option<u16>,
    pub user: Option<String>,
    /// Nama share (atau path export NFS), tanpa `/` di depan; tidak kosong.
    pub share: String,
}

const SCHEMES: [&str; 3] = ["smb", "afp", "nfs"];

impl ServerAddr {
    /// Terima `smb://192.168.1.5/Public`, `192.168.1.5/Public`, `\\nas\Public`, `//nas/Public`.
    /// Tanpa skema → SMB.
    pub fn parse(input: &str) -> Result<Self, String> {
        let text = input.trim().trim_matches(['"', '\'']);
        if text.is_empty() {
            return Err("Type a server address, e.g. smb://192.168.1.10/Public".into());
        }
        let (scheme, rest) = match text.split_once("://") {
            Some((s, r)) => (s.to_ascii_lowercase(), r.replace('\\', "/")),
            None => {
                let unified = text.replace('\\', "/");
                (
                    "smb".to_string(),
                    unified.trim_start_matches('/').to_string(),
                )
            }
        };
        if !SCHEMES.contains(&scheme.as_str()) {
            return Err("Only smb://, afp:// and nfs:// addresses are supported".into());
        }
        let (authority, path) = rest.split_once('/').unwrap_or((rest.as_str(), ""));
        let (user, hostport) = match authority.rsplit_once('@') {
            Some((u, h)) => (Some(u), h),
            None => (None, authority),
        };
        if user.is_some_and(|u| u.contains(':')) {
            return Err("Leave the password out of the address; you will be asked for it".into());
        }
        let (host, port) = split_host_port(hostport)?;
        let share = decode(path.trim_matches('/'));
        if share.is_empty() {
            return Err("Add the share name, e.g. smb://192.168.1.10/Public".into());
        }
        Ok(Self {
            scheme,
            host,
            port,
            user: user.filter(|u| !u.is_empty()).map(decode),
            share,
        })
    }

    /// Bentuk baku yang disimpan dan diberikan ke OS.
    pub fn url(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        let user = self
            .user
            .as_ref()
            .map_or(String::new(), |u| format!("{}@", encode(u)));
        let port = self.port.map_or(String::new(), |p| format!(":{p}"));
        let share = self
            .share
            .split('/')
            .map(encode)
            .collect::<Vec<_>>()
            .join("/");
        format!("{}://{user}{host}{port}/{share}", self.scheme)
    }

    /// Nama pendek untuk sidebar: `192.168.1.10/Public`.
    pub fn label(&self) -> String {
        format!("{}/{}", self.host, self.share)
    }

    /// Path UNC Windows (hanya SMB, tanpa port).
    pub fn unc(&self) -> Option<String> {
        (self.scheme == "smb" && self.port.is_none())
            .then(|| format!(r"\\{}\{}", self.host, self.share.replace('/', r"\")))
    }

    /// Apakah sumber mount OS (mis. `//user@192.168.1.10/Public`) adalah share ini.
    pub fn matches_mount_source(&self, source: &str) -> bool {
        let src = decode(source).to_ascii_lowercase();
        let Some(rest) = src
            .split_once("//")
            .map(|(_, r)| r)
            .or(src.strip_prefix("//"))
        else {
            return false;
        };
        let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        let host = host.split(':').next().unwrap_or(host);
        // Bonjour menambah `.local` / `._smb._tcp.local`.
        let ours = self.host.to_ascii_lowercase();
        let host_ok = host == ours || host.starts_with(&format!("{ours}."));
        host_ok && path.trim_matches('/') == self.share.to_ascii_lowercase()
    }
}

fn split_host_port(s: &str) -> Result<(String, Option<u16>), String> {
    let bad = || "That server address doesn't look right".to_string();
    let (host, port) = if let Some(inner) = s.strip_prefix('[') {
        let (h, tail) = inner.split_once(']').ok_or_else(bad)?;
        (h, tail.strip_prefix(':'))
    } else {
        match s.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') => (h, Some(p)),
            _ => (s, None),
        }
    };
    let ok = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':'));
    if !ok {
        return Err(bad());
    }
    let port = match port {
        Some(p) => Some(p.parse::<u16>().map_err(|_| bad())?),
        None => None,
    };
    Ok((host.to_string(), port))
}

fn encode(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            ' ' | '%' | '#' | '?' | '@' => format!("%{:02X}", c as u8),
            c => c.to_string(),
        })
        .collect()
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = (bytes[i] == b'%')
            .then(|| s.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match hex {
            Some(b) => {
                out.push(b);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_ip_unc_and_urls() {
        for (input, url) in [
            ("192.168.1.10/Public", "smb://192.168.1.10/Public"),
            ("smb://192.168.1.10/Public/", "smb://192.168.1.10/Public"),
            (r"\\nas\My Share", "smb://nas/My%20Share"),
            ("//nas/Media", "smb://nas/Media"),
            (
                "SMB://admin@10.0.0.2:4455/Docs",
                "smb://admin@10.0.0.2:4455/Docs",
            ),
            ("afp://mac.local/Backup", "afp://mac.local/Backup"),
            ("nfs://10.0.0.3/export/data", "nfs://10.0.0.3/export/data"),
            ("smb://[fe80::1]/Public", "smb://[fe80::1]/Public"),
        ] {
            assert_eq!(
                ServerAddr::parse(input).map(|a| a.url()).as_deref(),
                Ok(url),
                "{input}"
            );
        }
    }

    #[test]
    fn rejects_bad_input_and_passwords() {
        for input in [
            "",
            "  ",
            "smb://192.168.1.10",
            "ftp://x/y",
            "smb://a:b@host/s",
            "smb://ho st/s",
            "smb://h:99999/s",
        ] {
            assert!(ServerAddr::parse(input).is_err(), "{input}");
        }
    }

    #[test]
    fn unc_label_and_mount_matching() {
        let a = ServerAddr::parse("smb://192.168.1.10/My Share").unwrap();
        assert_eq!(a.unc().as_deref(), Some(r"\\192.168.1.10\My Share"));
        assert_eq!(a.label(), "192.168.1.10/My Share");
        assert!(a.matches_mount_source("//guest@192.168.1.10/My%20Share"));
        assert!(!a.matches_mount_source("//192.168.1.10/Other"));
        assert!(!a.matches_mount_source("//192.168.1.100/My Share"));
        let nas = ServerAddr::parse("smb://nas/Media").unwrap();
        assert!(nas.matches_mount_source("//user@nas._smb._tcp.local/Media"));
        assert!(!nas.matches_mount_source("/dev/disk3s1"));
    }
}
