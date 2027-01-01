//! Find, start and equip vPilot (Windows). On other systems everything
//! reports "not there".

use std::path::{Path, PathBuf};

use super::protokoll::Fehler;

/// File name of our plugin inside `vPilot\Plugins`.
pub const PLUGIN_DATEI: &str = "AeroAcars.VpilotBridge.dll";

#[cfg(vpilot_plugin_eingebettet)]
const PLUGIN_BYTES: Option<&[u8]> = Some(include_bytes!(env!("AEROACARS_VPILOT_PLUGIN_DLL")));
#[cfg(not(vpilot_plugin_eingebettet))]
const PLUGIN_BYTES: Option<&[u8]> = None;

/// This build carries the plugin (release builds on Windows).
pub const PLUGIN_ENTHALTEN: bool = PLUGIN_BYTES.is_some();

#[derive(Debug, Default)]
pub struct Erkennung {
    pub exe: Option<PathBuf>,
    pub laeuft: bool,
    pub plugin_installiert: Option<bool>,
    pub plugin_aktuell: Option<bool>,
}

/// vPilot.exe: path reported by the plugin first, then the installer's
/// `HKCU\Software\vPilot\Install_Dir`, then the default folder
/// (`%LOCALAPPDATA%\vPilot`).
pub fn exe_finden(gemeldet: Option<&str>) -> Option<PathBuf> {
    let mut kandidaten: Vec<PathBuf> = Vec::new();
    if let Some(p) = gemeldet {
        kandidaten.push(PathBuf::from(p));
    }
    if let Some(d) = reg_sz(r"Software\vPilot", "Install_Dir") {
        kandidaten.push(exe_im_ordner(&d));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        kandidaten.push(PathBuf::from(local).join("vPilot").join("vPilot.exe"));
    }
    kandidaten.into_iter().find(|p| p.is_file() && p.file_name().map(|n| n.eq_ignore_ascii_case("vPilot.exe")).unwrap_or(false))
}

/// `Install_Dir` names the folder; tolerate a full path to the exe too.
fn exe_im_ordner(pfad: &str) -> PathBuf {
    let p = PathBuf::from(pfad.trim().trim_matches('"'));
    if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        p
    } else {
        p.join("vPilot.exe")
    }
}

/// A `REG_SZ` value under `HKEY_CURRENT_USER`, trimmed; `None` when missing.
#[cfg(target_os = "windows")]
pub(crate) fn reg_sz(schluessel: &str, wert: &str) -> Option<String> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let breit = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (k, w) = (breit(schluessel), breit(wert));
    let mut puffer = vec![0u16; 1024];
    let mut bytes = (puffer.len() * 2) as u32;
    let rc = unsafe {
        RegGetValueW(HKEY_CURRENT_USER, k.as_ptr(), w.as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), puffer.as_mut_ptr().cast(), &mut bytes)
    };
    if rc != 0 {
        return None;
    }
    let laenge = (bytes as usize / 2).min(puffer.len());
    let s = String::from_utf16_lossy(&puffer[..laenge]).trim_end_matches('\0').trim().to_string();
    (!s.is_empty()).then_some(s)
}

#[cfg(not(target_os = "windows"))]
pub(crate) fn reg_sz(_schluessel: &str, _wert: &str) -> Option<String> {
    None
}

fn plugin_pfad(exe: &Path) -> Option<PathBuf> {
    exe.parent().map(|d| d.join("Plugins").join(PLUGIN_DATEI))
}

/// Installed plugin equals the one this client carries?
pub fn plugin_vergleichen(installiert: Option<&[u8]>, mitgebracht: Option<&[u8]>) -> (bool, Option<bool>) {
    match (installiert, mitgebracht) {
        (None, _) => (false, None),
        (Some(_), None) => (true, None),
        (Some(a), Some(b)) => (true, Some(a == b)),
    }
}

fn laeuft() -> bool {
    #[cfg(target_os = "windows")]
    {
        use sysinfo::{ProcessRefreshKind, RefreshKind, System};
        let sys = System::new_with_specifics(RefreshKind::new().with_processes(ProcessRefreshKind::new()));
        return sys.processes().values().any(|p| p.name().eq_ignore_ascii_case("vPilot.exe"));
    }
    #[allow(unreachable_code)]
    false
}

pub fn erkennen(gemeldet: Option<&str>) -> Erkennung {
    if !cfg!(target_os = "windows") {
        return Erkennung::default();
    }
    let Some(exe) = exe_finden(gemeldet) else {
        return Erkennung { laeuft: laeuft(), ..Default::default() };
    };
    let installiert = plugin_pfad(&exe).and_then(|p| std::fs::read(p).ok());
    let (da, aktuell) = plugin_vergleichen(installiert.as_deref(), PLUGIN_BYTES);
    Erkennung { exe: Some(exe), laeuft: laeuft(), plugin_installiert: Some(da), plugin_aktuell: aktuell }
}

pub fn starten(gemeldet: Option<&str>) -> Result<(), Fehler> {
    // Prüfen und Starten in einem Stück, sonst starten zwei Klicks zweimal.
    static START: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _start = START.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    if laeuft() {
        return Ok(());
    }
    let exe = exe_finden(gemeldet).ok_or_else(|| Fehler::neu("vpilot_nicht_gefunden", "vPilot wurde nicht gefunden"))?;
    // Ohne geerbte Handles, siehe `abgekoppelt`.
    super::abgekoppelt::starten(&exe, &[]).map(|_| ()).map_err(|e| Fehler::neu("vpilot_start_fehlgeschlagen", e.to_string()))
}

/// Copy the carried plugin into `vPilot\Plugins`. vPilot must be closed:
/// it keeps loaded plugins locked, and only loads plugins at start anyway.
pub fn plugin_installieren(gemeldet: Option<&str>) -> Result<(), Fehler> {
    let bytes = PLUGIN_BYTES.ok_or_else(|| Fehler::neu("plugin_nicht_enthalten", "Diese AeroACARS-Fassung bringt das Plugin nicht mit"))?;
    let exe = exe_finden(gemeldet).ok_or_else(|| Fehler::neu("vpilot_nicht_gefunden", "vPilot wurde nicht gefunden"))?;
    if laeuft() {
        return Err(Fehler::neu("vpilot_laeuft", "Bitte vPilot zuerst schließen"));
    }
    let ziel = plugin_pfad(&exe).ok_or_else(|| Fehler::neu("vpilot_nicht_gefunden", "vPilot-Ordner unbekannt"))?;
    if let Some(d) = ziel.parent() {
        std::fs::create_dir_all(d).map_err(|e| Fehler::neu("plugin_kopieren_fehlgeschlagen", e.to_string()))?;
    }
    // Write next to it and rename, so a half-written DLL is never loaded.
    let tmp = ziel.with_extension("dll.neu");
    std::fs::write(&tmp, bytes).map_err(|e| Fehler::neu("plugin_kopieren_fehlgeschlagen", e.to_string()))?;
    std::fs::rename(&tmp, &ziel).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        Fehler::neu("plugin_kopieren_fehlgeschlagen", e.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vergleich_installiert_gegen_mitgebracht() {
        assert_eq!(plugin_vergleichen(None, Some(b"a")), (false, None));
        assert_eq!(plugin_vergleichen(Some(b"a"), None), (true, None));
        assert_eq!(plugin_vergleichen(Some(b"a"), Some(b"a")), (true, Some(true)));
        assert_eq!(plugin_vergleichen(Some(b"a"), Some(b"b")), (true, Some(false)));
    }

    #[test]
    fn gemeldeter_pfad_muss_vpilot_exe_sein() {
        let dir = std::env::temp_dir().join(format!("aeroacars-vpilot-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let falsch = dir.join("cmd.exe");
        std::fs::write(&falsch, b"x").unwrap();
        let richtig = dir.join("vPilot.exe");
        std::fs::write(&richtig, b"x").unwrap();
        // LOCALAPPDATA may hold a real vPilot on a dev PC; only check that a
        // wrong file name from the plugin is never used.
        assert_ne!(exe_finden(Some(falsch.to_str().unwrap())), Some(falsch.clone()));
        assert_eq!(exe_finden(Some(richtig.to_str().unwrap())), Some(richtig.clone()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ohne_windows_nichts_erkannt() {
        if !cfg!(target_os = "windows") {
            let e = erkennen(None);
            assert!(e.exe.is_none() && !e.laeuft && e.plugin_installiert.is_none());
        }
    }
}
