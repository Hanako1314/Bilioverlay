use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use directories::BaseDirs;
use rusqlite::{Connection, OpenFlags};

pub fn import_cookies() -> Result<usize> {
    let profiles = firefox_profile_paths()?;
    let mut found = BTreeMap::<String, String>::new();

    for profile in profiles {
        let database = profile.join("cookies.sqlite");
        if !database.is_file() {
            continue;
        }
        // Read a private snapshot including Firefox's WAL. immutable=1 on the
        // live database skips its WAL and can silently return stale cookies.
        let Some(snapshot) = CookieDbSnapshot::create(&database).ok() else {
            continue;
        };
        let connection = match Connection::open_with_flags(
            snapshot.database(),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        ) {
            Ok(connection) => connection,
            Err(_) => continue,
        };
        let _ = connection.busy_timeout(Duration::from_secs(2));
        let Ok(mut statement) = connection.prepare(
            "SELECT name, value FROM moz_cookies
             WHERE host LIKE '%bilibili.com' OR host LIKE '%bilibili.cn'
             ORDER BY LENGTH(host) DESC, name",
        ) else {
            continue;
        };
        let rows = statement.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        });
        if let Ok(rows) = rows {
            for row in rows.flatten() {
                found.entry(row.0).or_insert(row.1);
            }
        }
    }

    if !found.contains_key("SESSDATA") {
        bail!(
            "没有在 Firefox 配置文件中找到 B 站 SESSDATA。请确认 Firefox 已登录 B 站，然后重试。"
        );
    }

    let cookie = found
        .iter()
        .map(|(name, value)| format!("{name}={value}"))
        .collect::<Vec<_>>()
        .join("; ");
    let target = cookie_file_path()?;
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).with_context(|| format!("无法创建目录 {}", parent.display()))?;
    }
    write_private_file(&target, cookie.as_bytes())?;
    Ok(found.len())
}

struct CookieDbSnapshot {
    dir: PathBuf,
}

impl CookieDbSnapshot {
    fn create(database: &Path) -> Result<Self> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "bilioverlay-firefox-{}-{nanos}",
            std::process::id()
        ));
        fs::create_dir(&dir)?;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        let snapshot = Self { dir };
        let name = database
            .file_name()
            .context("invalid Firefox cookie database path")?;
        let snapshot_db = snapshot.dir.join(name);
        fs::copy(database, &snapshot_db)?;
        for suffix in ["-wal", "-shm"] {
            let source = PathBuf::from(format!("{}{suffix}", database.display()));
            if source.exists() {
                fs::copy(
                    source,
                    PathBuf::from(format!("{}{suffix}", snapshot_db.display())),
                )?;
            }
        }
        Ok(snapshot)
    }

    fn database(&self) -> PathBuf {
        self.dir.join("cookies.sqlite")
    }
}

impl Drop for CookieDbSnapshot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn cookie_file_path() -> Result<PathBuf> {
    let config = BaseDirs::new()
        .context("无法确定用户配置目录")?
        .config_dir()
        .join("bilioverlay");
    Ok(config.join("bilibili-cookie.txt"))
}

fn write_private_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut options = OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .with_context(|| format!("无法写入 Cookie 文件 {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(bytes)
        .with_context(|| format!("无法写入 Cookie 文件 {}", path.display()))
}

fn firefox_profile_paths() -> Result<Vec<PathBuf>> {
    let base_dirs = BaseDirs::new().context("无法确定用户目录")?;
    let home = base_dirs.home_dir();
    let roots = [
        home.join(".mozilla/firefox"),
        home.join(".config/mozilla/firefox"),
        home.join(".var/app/org.mozilla.firefox/.mozilla/firefox"),
        home.join(".var/app/org.mozilla.firefox/.config/mozilla/firefox"),
        home.join("snap/firefox/common/.mozilla/firefox"),
    ];
    let mut result = Vec::new();

    for root in roots {
        let ini = root.join("profiles.ini");
        let Ok(contents) = fs::read_to_string(&ini) else {
            continue;
        };
        let install_default =
            fs::read_to_string(root.join("installs.ini"))
                .ok()
                .and_then(|contents| {
                    contents.lines().find_map(|line| {
                        let (key, value) = line.trim().split_once('=')?;
                        (key == "Default").then(|| root.join(value.trim()))
                    })
                });
        let mut section = String::new();
        let mut path_value: Option<String> = None;
        let mut relative = true;
        let mut is_default = false;
        let mut profiles = Vec::new();
        let flush = |section: &str,
                     path_value: &mut Option<String>,
                     relative: bool,
                     is_default: bool,
                     profiles: &mut Vec<(PathBuf, bool)>| {
            if (section.starts_with("Profile") || section.starts_with("Install"))
                && path_value.is_some()
            {
                let value = path_value.take().unwrap();
                let value_path = PathBuf::from(value);
                let full = if relative {
                    root.join(value_path)
                } else {
                    value_path
                };
                profiles.push((full, is_default));
            }
        };
        for line in contents.lines().map(str::trim) {
            if line.starts_with('[') && line.ends_with(']') {
                flush(
                    &section,
                    &mut path_value,
                    relative,
                    is_default,
                    &mut profiles,
                );
                section = line[1..line.len() - 1].to_owned();
                path_value = None;
                relative = true;
                is_default = false;
            } else if let Some((key, value)) = line.split_once('=') {
                match key.trim() {
                    "Path" => path_value = Some(value.trim().to_owned()),
                    "IsRelative" => relative = value.trim() != "0",
                    "Default" => is_default = value.trim() == "1",
                    _ => {}
                }
            }
        }
        flush(
            &section,
            &mut path_value,
            relative,
            is_default,
            &mut profiles,
        );
        profiles.sort_by_key(|(profile, is_default)| {
            (install_default.as_ref() != Some(profile), !is_default)
        });
        result.extend(profiles.into_iter().map(|(profile, _)| profile));
    }

    if result.is_empty() {
        bail!("没有找到 Firefox 配置文件。请确认使用标准版或 Flatpak 版 Firefox。");
    }
    Ok(result)
}
