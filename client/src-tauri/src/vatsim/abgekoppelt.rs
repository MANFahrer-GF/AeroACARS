//! Fremdprogramme (Pilot Ears, vPilot) starten, ohne dass sie Handles von
//! AeroACARS erben.
//!
//! Anlass 14.12.2026 (Thomas' Sim-PC): Nach dem Update auf 3.3.5 fanden
//! HUD und Stream Deck keine Verbindung. Port 47847 gehörte einem schon
//! beendeten AeroACARS, offen gehalten von dem Pilot Ears, das es
//! gestartet hatte. Ursache: tokio/mio legt Sockets unter Windows mit
//! schlichtem `socket()` an (vererbbar), und `std::process::Command`
//! startet immer mit `bInheritHandles = TRUE`. Jedes so gestartete
//! Programm bekam damit die Lauscher von Panel-Server und Sim-Tablet mit.
//! Überlebte es AeroACARS (Update, Neustart), blieben die Ports belegt.
//!
//! Unter Windows startet [`starten`] deshalb über `CreateProcessW` mit
//! `bInheritHandles = FALSE`. Andere Systeme setzen ohnehin `CLOEXEC`.

use std::path::Path;

/// Startet `exe` mit `args`, Arbeitsordner = Ordner von `exe`. Gibt die
/// Prozessnummer zurück. Der Prozess läuft unabhängig weiter.
pub fn starten(exe: &Path, args: &[&str]) -> std::io::Result<u32> {
    #[cfg(windows)]
    {
        windows_starten(exe, args)
    }
    #[cfg(not(windows))]
    {
        let mut cmd = std::process::Command::new(exe);
        cmd.args(args);
        if let Some(d) = exe.parent() {
            cmd.current_dir(d);
        }
        cmd.spawn().map(|c| c.id())
    }
}

/// Befehlszeile nach den Regeln von `CommandLineToArgvW`: jedes Stück in
/// Anführungszeichen, Backslashes vor einem `"` verdoppelt.
#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) fn befehlszeile(exe: &Path, args: &[&str]) -> String {
    let mut zeile = String::new();
    for (i, teil) in std::iter::once(exe.to_string_lossy().as_ref()).chain(args.iter().copied()).enumerate() {
        if i > 0 {
            zeile.push(' ');
        }
        zeile.push('"');
        let mut backslashes = 0usize;
        for c in teil.chars() {
            match c {
                '\\' => backslashes += 1,
                '"' => {
                    zeile.extend(std::iter::repeat_n('\\', backslashes * 2 + 1));
                    zeile.push('"');
                    backslashes = 0;
                }
                _ => {
                    zeile.extend(std::iter::repeat_n('\\', backslashes));
                    zeile.push(c);
                    backslashes = 0;
                }
            }
        }
        // Vor dem schließenden `"` zählen Backslashes doppelt.
        zeile.extend(std::iter::repeat_n('\\', backslashes * 2));
        zeile.push('"');
    }
    zeile
}

#[cfg(windows)]
fn windows_starten(exe: &Path, args: &[&str]) -> std::io::Result<u32> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::{CloseHandle, FALSE};
    use windows_sys::Win32::System::Threading::{
        CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW,
    };

    fn breit(s: &std::ffi::OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }
    let anwendung = breit(exe.as_os_str());
    let mut zeile = breit(std::ffi::OsStr::new(&befehlszeile(exe, args)));
    let ordner = exe.parent().map(|d| breit(d.as_os_str()));
    // SAFETY: Alle Zeiger zeigen auf lebende, nullterminierte Puffer bzw.
    // auf null initialisierte Strukturen; `zeile` ist veränderbar, wie
    // CreateProcessW es verlangt.
    unsafe {
        let mut start: STARTUPINFOW = std::mem::zeroed();
        start.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        let mut info: PROCESS_INFORMATION = std::mem::zeroed();
        let ok = CreateProcessW(
            anwendung.as_ptr(),
            zeile.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            FALSE, // der eigentliche Punkt: nichts vererben
            0,
            std::ptr::null(),
            ordner.as_ref().map_or(std::ptr::null(), |o| o.as_ptr()),
            &start,
            &mut info,
        );
        if ok == 0 {
            return Err(std::io::Error::last_os_error());
        }
        CloseHandle(info.hThread);
        CloseHandle(info.hProcess);
        Ok(info.dwProcessId)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn befehlszeile_setzt_anfuehrungszeichen_und_maskiert() {
        let exe = Path::new(r"C:\Users\A B\AppData\Local\PilotEars\current\PilotEars.exe");
        assert_eq!(
            befehlszeile(exe, &["--headless"]),
            r#""C:\Users\A B\AppData\Local\PilotEars\current\PilotEars.exe" "--headless""#
        );
        assert_eq!(befehlszeile(Path::new("x"), &[r#"a"b"#, r"c\", r#"d\"e"#]), r#""x" "a\"b" "c\\" "d\\\"e""#);
    }

    /// Die Nachstellung von Thomas' Sim-PC: AeroACARS lauscht, startet ein
    /// Fremdprogramm und gibt den Port frei (Neustart). Danach muss der
    /// Port wieder zu haben sein, solange das Fremdprogramm noch läuft.
    #[cfg(windows)]
    fn port_frei_nach_start(mit_std_command: bool) -> bool {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let lauscher = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = lauscher.local_addr().unwrap();
            // Lebt ~8 s: länger als die Prüfung unten.
            let cmd = Path::new(r"C:\Windows\System32\PING.EXE");
            let args = ["-n", "9", "127.0.0.1"];
            let pid = if mit_std_command {
                std::process::Command::new(cmd)
                    .args(args)
                    .stdout(std::process::Stdio::null())
                    .spawn()
                    .unwrap()
                    .id()
            } else {
                starten(cmd, &args).unwrap()
            };
            drop(lauscher);
            // Bis 3 s: ein anderer Test, der gerade kurz ein Programm startet,
            // kann den Lauscher für Millisekunden mitnehmen. Ein echtes Erbe
            // (PING lebt 8 s) hält ihn länger.
            let mut frei = false;
            for _ in 0..15 {
                tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                if tokio::net::TcpListener::bind(addr).await.is_ok() {
                    frei = true;
                    break;
                }
            }
            let _ = std::process::Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).output();
            frei
        })
    }

    /// Beide Fälle nacheinander in EINEM Test: parallel liefen sie im selben
    /// Prozess, und der per `std::process::Command` gestartete Gegenprobe-
    /// Prozess erbte auch den Lauscher des anderen Falls (CI 14.12.2026).
    /// Gegenprobe: der alte Weg belegt den Port weiter. Wird sie je falsch,
    /// erbt Windows/mio nicht mehr und der eigene Startweg ist entbehrlich.
    #[cfg(windows)]
    #[test]
    fn gestartetes_programm_haelt_keinen_port_von_aeroacars() {
        assert!(port_frei_nach_start(false), "Kindprozess hat den Lauscher geerbt");
        assert!(!port_frei_nach_start(true), "Gegenprobe: std::process::Command vererbt den Lauscher nicht mehr");
    }
}
