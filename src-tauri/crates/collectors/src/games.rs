//! Game detection from local store data only (no network, no scraping).
//! Steam (libraryfolders.vdf + appmanifest_*.acf), Epic (.item manifests),
//! GOG and Ubisoft (registry), Riot (known install paths), Xbox/GDK
//! (MSIX packages with MicrosoftGame.config). Never touches game processes.

use crate::win::reg_string;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Launch {
    /// "url" (store protocol), "exe" or "aumid" (Store app id).
    pub kind: String,
    pub target: String,
    #[serde(default)]
    pub args: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: String,
    pub name: String,
    pub store: String,
    pub install_dir: Option<String>,
    pub launch: Launch,
    pub art_path: Option<String>,
    pub size_bytes: Option<u64>,
    pub last_played: Option<i64>,
}

/// Minimal VDF/ACF tokenizer: returns (key, value) pairs in order, with "{"/"}" as markers.
pub fn vdf_tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let mut s = String::new();
                while let Some(c) = chars.next() {
                    match c {
                        '\\' => {
                            if let Some(n) = chars.next() {
                                s.push(match n {
                                    'n' => '\n',
                                    't' => '\t',
                                    other => other,
                                });
                            }
                        }
                        '"' => break,
                        _ => s.push(c),
                    }
                }
                out.push(s);
            }
            '{' => out.push("{".into()),
            '}' => out.push("}".into()),
            '/' if chars.peek() == Some(&'/') => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Values of `key` at any depth.
pub fn vdf_values(tokens: &[String], key: &str) -> Vec<String> {
    let mut v = Vec::new();
    for w in tokens.windows(2) {
        if w[0].eq_ignore_ascii_case(key) && w[1] != "{" && w[1] != "}" {
            v.push(w[1].clone());
        }
    }
    v
}

fn first(tokens: &[String], key: &str) -> Option<String> {
    vdf_values(tokens, key).into_iter().next()
}

fn dir_size_quick(p: &Path) -> Option<u64> {
    let _ = p;
    None
}

pub fn steam() -> Vec<Game> {
    let Some(steam) = reg_string(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath") else { return vec![] };
    let steam = PathBuf::from(steam.replace('/', "\\"));
    let mut libs = vec![steam.clone()];
    if let Ok(t) = std::fs::read_to_string(steam.join(r"steamapps\libraryfolders.vdf")) {
        for p in vdf_values(&vdf_tokens(&t), "path") {
            let pb = PathBuf::from(p);
            if !libs.iter().any(|l| l.as_os_str().eq_ignore_ascii_case(pb.as_os_str())) {
                libs.push(pb);
            }
        }
    }
    let mut out = Vec::new();
    for lib in libs {
        let apps = lib.join("steamapps");
        let Ok(rd) = std::fs::read_dir(&apps) else { continue };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if !(n.starts_with("appmanifest_") && n.ends_with(".acf")) {
                continue;
            }
            let Ok(t) = std::fs::read_to_string(e.path()) else { continue };
            let tk = vdf_tokens(&t);
            let (Some(appid), Some(name)) = (first(&tk, "appid"), first(&tk, "name")) else { continue };
            // Redistributables and tools, not games.
            if ["228980", "1070560", "1391110", "1493710"].contains(&appid.as_str()) || name.starts_with("Steamworks") || name.starts_with("Proton") {
                continue;
            }
            let installdir = first(&tk, "installdir").map(|d| apps.join("common").join(d));
            let art = [
                steam.join(format!(r"appcache\librarycache\{appid}_library_600x900.jpg")),
                steam.join(format!(r"appcache\librarycache\{appid}\library_600x900.jpg")),
                steam.join(format!(r"appcache\librarycache\{appid}_header.jpg")),
                steam.join(format!(r"appcache\librarycache\{appid}\header.jpg")),
            ]
            .into_iter()
            .find(|p| p.is_file());
            out.push(Game {
                id: format!("steam:{appid}"),
                name,
                store: "Steam".into(),
                install_dir: installdir.map(|p| p.display().to_string()),
                launch: Launch { kind: "url".into(), target: format!("steam://rungameid/{appid}"), args: String::new() },
                art_path: art.map(|p| p.display().to_string()),
                size_bytes: first(&tk, "SizeOnDisk").and_then(|s| s.parse().ok()),
                last_played: first(&tk, "LastPlayed").and_then(|s| s.parse::<i64>().ok()).filter(|v| *v > 0).map(|s| s * 1000),
            });
        }
    }
    out
}

pub fn epic() -> Vec<Game> {
    let dir = PathBuf::from(std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into())).join(r"Epic\EpicGamesLauncher\Data\Manifests");
    let Ok(rd) = std::fs::read_dir(dir) else { return vec![] };
    let mut out = Vec::new();
    for e in rd.flatten() {
        if e.path().extension().and_then(|x| x.to_str()) != Some("item") {
            continue;
        }
        let Ok(t) = std::fs::read_to_string(e.path()) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) else { continue };
        let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(str::to_string);
        let (Some(name), Some(ns), Some(item), Some(app)) = (s("DisplayName"), s("CatalogNamespace"), s("CatalogItemId"), s("AppName")) else { continue };
        if v.get("bIsApplication").and_then(|b| b.as_bool()) == Some(false) {
            continue;
        }
        out.push(Game {
            id: format!("epic:{app}"),
            name,
            store: "Epic Games".into(),
            install_dir: s("InstallLocation"),
            launch: Launch { kind: "url".into(), target: format!("com.epicgames.launcher://apps/{ns}%3A{item}%3A{app}?action=launch&silent=true"), args: String::new() },
            art_path: None,
            size_bytes: v.get("InstallSize").and_then(|x| x.as_u64()),
            last_played: None,
        });
    }
    out
}

fn reg_children(path: &str) -> Vec<String> {
    use windows_sys::Win32::System::Registry::{RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, HKEY, KEY_READ};
    let w = crate::win::wide(path);
    let mut h: HKEY = std::ptr::null_mut();
    if unsafe { RegOpenKeyExW(HKEY_LOCAL_MACHINE, w.as_ptr(), 0, KEY_READ, &mut h) } != 0 {
        return vec![];
    }
    let mut out = Vec::new();
    for i in 0.. {
        let mut name = [0u16; 256];
        let mut len = 256u32;
        if unsafe { RegEnumKeyExW(h, i, name.as_mut_ptr(), &mut len, std::ptr::null(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut()) } != 0 {
            break;
        }
        out.push(String::from_utf16_lossy(&name[..len as usize]));
    }
    unsafe { RegCloseKey(h) };
    out
}

pub fn gog() -> Vec<Game> {
    let base = r"SOFTWARE\WOW6432Node\GOG.com\Games";
    reg_children(base)
        .into_iter()
        .filter_map(|id| {
            let k = format!(r"{base}\{id}");
            let name = reg_string(HKEY_LOCAL_MACHINE, &k, "gameName")?;
            let exe = reg_string(HKEY_LOCAL_MACHINE, &k, "exe")?;
            Some(Game {
                id: format!("gog:{id}"),
                name,
                store: "GOG".into(),
                install_dir: reg_string(HKEY_LOCAL_MACHINE, &k, "path"),
                launch: Launch { kind: "exe".into(), target: exe, args: reg_string(HKEY_LOCAL_MACHINE, &k, "launchParam").unwrap_or_default() },
                art_path: None,
                size_bytes: None,
                last_played: None,
            })
        })
        .collect()
}

pub fn ubisoft() -> Vec<Game> {
    let base = r"SOFTWARE\WOW6432Node\Ubisoft\Launcher\Installs";
    reg_children(base)
        .into_iter()
        .filter_map(|id| {
            let dir = reg_string(HKEY_LOCAL_MACHINE, &format!(r"{base}\{id}"), "InstallDir")?;
            let name = Path::new(dir.trim_end_matches(['/', '\\'])).file_name()?.to_string_lossy().to_string();
            Some(Game {
                id: format!("ubisoft:{id}"),
                name,
                store: "Ubisoft Connect".into(),
                install_dir: Some(dir.replace('/', "\\")),
                launch: Launch { kind: "url".into(), target: format!("uplay://launch/{id}/0"), args: String::new() },
                art_path: None,
                size_bytes: None,
                last_played: None,
            })
        })
        .collect()
}

pub fn riot() -> Vec<Game> {
    let client = PathBuf::from(r"C:\Riot Games\Riot Client\RiotClientServices.exe");
    if !client.is_file() {
        return vec![];
    }
    [("league_of_legends", "League of Legends", r"C:\Riot Games\League of Legends"), ("valorant", "VALORANT", r"C:\Riot Games\VALORANT\live")]
        .into_iter()
        .filter(|(_, _, dir)| Path::new(dir).is_dir())
        .map(|(product, name, dir)| Game {
            id: format!("riot:{product}"),
            name: name.into(),
            store: "Riot".into(),
            install_dir: Some(dir.into()),
            launch: Launch { kind: "exe".into(), target: client.display().to_string(), args: format!("--launch-product={product} --launch-patchline=live") },
            art_path: None,
            size_bytes: dir_size_quick(Path::new(dir)),
            last_played: None,
        })
        .collect()
}

/// Xbox / Game Pass PC games are MSIX packages that ship a MicrosoftGame.config.
pub fn xbox(store_apps: &[crate::apps::InstalledApp]) -> Vec<Game> {
    store_apps
        .iter()
        .filter(|a| a.install_location.as_deref().is_some_and(|l| Path::new(l).join("MicrosoftGame.config").is_file()))
        .filter_map(|a| {
            Some(Game {
                id: format!("xbox:{}", a.package_family.clone()?),
                name: a.name.clone(),
                store: "Xbox / Microsoft Store".into(),
                install_dir: a.install_location.clone(),
                launch: Launch { kind: "aumid".into(), target: a.app_user_model_id.clone()?, args: String::new() },
                art_path: None,
                size_bytes: None,
                last_played: None,
            })
        })
        .collect()
}

#[derive(Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StoreStatus {
    pub store: &'static str,
    pub detected: usize,
    pub note: Option<&'static str>,
}

pub fn detect() -> (Vec<Game>, Vec<StoreStatus>) {
    let s = steam();
    let e = epic();
    let g = gog();
    let u = ubisoft();
    let r = riot();
    let x = xbox(&crate::apps::store_apps().unwrap_or_default());
    let status = vec![
        StoreStatus { store: "Steam", detected: s.len(), note: None },
        StoreStatus { store: "Epic Games", detected: e.len(), note: None },
        StoreStatus { store: "GOG", detected: g.len(), note: None },
        StoreStatus { store: "Ubisoft Connect", detected: u.len(), note: Some("Best effort: names come from install folder names") },
        StoreStatus { store: "Riot", detected: r.len(), note: Some("Best effort: default install folders only") },
        StoreStatus { store: "Xbox / Microsoft Store", detected: x.len(), note: Some("Best effort: MSIX games with MicrosoftGame.config") },
        StoreStatus { store: "EA app", detected: 0, note: Some("Not detected: the EA app keeps no documented local game list. Add games manually.") },
        StoreStatus { store: "Battle.net", detected: 0, note: Some("Not detected: Battle.net's local database is undocumented. Add games manually.") },
    ];
    let mut all: Vec<Game> = [s, e, g, u, r, x].concat();
    all.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    (all, status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_library_folders_and_manifests() {
        let lib = r#""libraryfolders" { "0" { "path" "C:\\Program Files (x86)\\Steam" "apps" { "228980" "1" } } "1" { "path" "D:\\SteamLibrary" } }"#;
        assert_eq!(vdf_values(&vdf_tokens(lib), "path"), vec![r"C:\Program Files (x86)\Steam", r"D:\SteamLibrary"]);
        let acf = "\"AppState\"\n{\n\t\"appid\"\t\t\"730\"\n\t\"name\"\t\t\"Counter-Strike 2\" // comment\n\t\"installdir\"\t\t\"Counter-Strike Global Offensive\"\n\t\"SizeOnDisk\"\t\t\"123\"\n}";
        let t = vdf_tokens(acf);
        assert_eq!(first(&t, "appid").as_deref(), Some("730"));
        assert_eq!(first(&t, "name").as_deref(), Some("Counter-Strike 2"));
        assert_eq!(first(&t, "SizeOnDisk").as_deref(), Some("123"));
    }
}
