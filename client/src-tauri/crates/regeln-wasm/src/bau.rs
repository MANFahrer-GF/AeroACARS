//! Bauteile fuer Regeln: Quellen bestellen, Werte lesen, Felder setzen,
//! eigene Anzeigen und Meldungen — und der Ablauf eines Takts.

use std::collections::BTreeMap;

use serde_json::Value;
use sim_core::regelschicht::{Anzeige, AnzeigeArt, Ausgabe, Eingabe, Flugzeug, Meldung, Quelle, Wert, Zahltyp};

/// Eine Regel: wann sie greift, was sie liest, was sie rechnet.
pub struct Regel {
    pub name: &'static str,
    /// Nach der Flugzeugkennung; wird nur beim ersten Takt gefragt.
    pub passt: fn(&Eingabe) -> bool,
    pub quellen: fn() -> Vec<Quelle>,
    /// Felder des Snapshots, die [`Takt::feld`] lesen darf.
    pub braucht: &'static [&'static str],
    pub anzeigen: fn() -> Vec<Anzeige>,
    pub rechnen: fn(&mut Takt),
}

/// Gedaechtnis ueber die Takte eines Flugzeugs.
#[derive(Default)]
pub struct Stand {
    aktiv: Vec<usize>,
    merker: BTreeMap<String, f64>,
}

/// Ein Takt aus Sicht einer Regel.
pub struct Takt<'a> {
    pub ein: &'a Eingabe,
    aus: &'a mut Ausgabe,
    regel: &'static str,
    merker: &'a mut BTreeMap<String, f64>,
}

pub fn takt(alle: &'static [Regel], stand: &mut Stand, ein: &Eingabe) -> Ausgabe {
    let mut aus = Ausgabe::default();
    if ein.neu {
        *stand = Stand::default();
        stand.aktiv = (0..alle.len()).filter(|i| (alle[*i].passt)(ein)).collect();
        let aktiv = || stand.aktiv.iter().map(|i| &alle[*i]);
        let mut quellen: Vec<Quelle> = Vec::new();
        for q in aktiv().flat_map(|r| (r.quellen)()) {
            if !quellen.contains(&q) {
                quellen.push(q);
            }
        }
        aus.quellen = Some(quellen);
        aus.braucht = Some(aktiv().flat_map(|r| r.braucht.iter().map(|f| f.to_string())).collect());
        aus.anzeigen = Some(aktiv().flat_map(|r| (r.anzeigen)()).collect());
        // Ohne Regel reicht ein seltener Blick; ein anderes Flugzeug weckt
        // den Client sofort.
        aus.takt_ms = Some(if stand.aktiv.is_empty() { 60_000 } else { 100 });
    }
    if !stand.aktiv.is_empty() {
        aus.name = Some(stand.aktiv.iter().map(|i| alle[*i].name).collect::<Vec<_>>().join(" + "));
    }
    for i in &stand.aktiv {
        let r = &alle[*i];
        (r.rechnen)(&mut Takt { ein, aus: &mut aus, regel: r.name, merker: &mut stand.merker });
    }
    aus
}

impl Takt<'_> {
    /// Wert einer Quelle. `None`, solange der Simulator nichts geliefert hat
    /// oder (X-Plane ohne Plugin) nur eine 0 kommt, von der niemand weiss, ob
    /// es den Dataref gibt.
    pub fn z(&mut self, id: &str) -> Option<f64> {
        let w = match self.ein.werte.get(id)? {
            Wert::Zahl(z) => *z,
            Wert::Schalter(b) => f64::from(u8::from(*b)),
            Wert::Text(_) => return None,
        };
        if self.ein.unbestaetigt.contains(id) && !self.war_einmal(id, w != 0.0) {
            return None;
        }
        Some(w)
    }

    pub fn text(&self, id: &str) -> Option<&str> {
        match self.ein.werte.get(id)? {
            Wert::Text(t) if !t.is_empty() => Some(t),
            _ => None,
        }
    }

    /// Schalter: ungleich 0.
    pub fn an(&mut self, id: &str) -> Option<bool> {
        self.z(id).map(|v| v != 0.0)
    }

    /// Riegel „erst gueltig, wenn einmal an“: `None`, bis `wert` in diesem
    /// Flugzeug einmal ungleich 0 war. Fuer Variablen, die ein Muster zwar
    /// kennt, aber nie bewegt.
    pub fn nach_einmal_an(&mut self, id: &str) -> Option<f64> {
        let w = self.z(id)?;
        self.war_einmal(id, w != 0.0).then_some(w)
    }

    /// War die Bedingung `name` in diesem Flugzeug schon einmal wahr?
    pub fn war_einmal(&mut self, name: &str, jetzt: bool) -> bool {
        let k = format!("einmal/{}/{name}", self.regel);
        if jetzt {
            self.merken(&k, 1.0);
        }
        self.gemerkt(&k).is_some()
    }

    /// Wie lange (ms) `jetzt` ununterbrochen wahr ist; 0, wenn nicht.
    pub fn seit(&mut self, name: &str, jetzt: bool) -> i64 {
        let k = format!("seit/{}/{name}", self.regel);
        if !jetzt {
            self.merker.remove(&k);
            return 0;
        }
        let ab = *self.merker.entry(k).or_insert(self.ein.jetzt_ms as f64);
        self.ein.jetzt_ms - ab as i64
    }

    pub fn merken(&mut self, name: &str, wert: f64) {
        self.merker.insert(name.to_string(), wert);
    }

    pub fn gemerkt(&self, name: &str) -> Option<f64> {
        self.merker.get(name).copied()
    }

    /// Feld des Snapshots, wie die eingebaute Logik es liest (oder eine
    /// fruehere Regel dieses Takts es gesetzt hat).
    pub fn feld(&self, name: &str) -> Option<&Value> {
        self.aus.felder.get(name).or_else(|| self.ein.felder.get(name)).filter(|v| !v.is_null())
    }

    pub fn feld_z(&self, name: &str) -> Option<f64> {
        self.feld(name)?.as_f64()
    }

    pub fn feld_an(&self, name: &str) -> Option<bool> {
        self.feld(name)?.as_bool()
    }

    /// Feld setzen; `None` heisst „unbekannt“, nicht 0.
    pub fn setze<T: Into<Value>>(&mut self, feld: &str, wert: Option<T>) {
        self.aus.felder.insert(feld.to_string(), wert.map_or(Value::Null, Into::into));
    }

    /// Nur setzen, wenn es etwas zu setzen gibt; sonst bleibt der Wert der
    /// eingebauten Logik.
    pub fn setze_wenn<T: Into<Value>>(&mut self, feld: &str, wert: Option<T>) {
        if wert.is_some() {
            self.setze(feld, wert);
        }
    }

    /// Quellenliste ersetzen, wenn sie sich erst aus dem Flugzeug ergibt; gilt
    /// ab dem naechsten Takt.
    pub fn quellen_setzen(&mut self, quellen: Vec<Quelle>) {
        self.aus.quellen = Some(quellen);
    }

    /// Eigene Anzeige; `None` = unbekannt.
    pub fn zeige(&mut self, id: &str, wert: Option<Wert>) {
        if let Some(w) = wert {
            self.aus.werte.insert(id.to_string(), w);
        }
    }

    /// Zeile im Flugprotokoll, wenn `an` wechselt. Der erste bekannte Stand
    /// meldet nichts, `None` aendert nichts.
    pub fn melde_wechsel(&mut self, name: &str, an: Option<bool>, text_an: &str, text_aus: &str) {
        let Some(an) = an else { return };
        let k = format!("wechsel/{}/{name}", self.regel);
        let neu = f64::from(u8::from(an));
        if self.gemerkt(&k).is_some_and(|alt| alt != neu) {
            self.melde(if an { text_an } else { text_aus });
        }
        self.merken(&k, neu);
    }

    pub fn melde(&mut self, text: &str) {
        self.aus.meldungen.push(Meldung { text: text.to_string(), ..Default::default() });
    }
}

// ---- Flugzeug erkennen -----------------------------------------------------

pub fn ist_msfs(e: &Eingabe) -> bool {
    e.sim.to_lowercase().starts_with("msfs")
}

pub fn ist_xplane(e: &Eingabe) -> bool {
    e.sim.to_lowercase().starts_with("x")
}

fn klein(t: &Option<String>) -> String {
    t.as_deref().unwrap_or("").to_lowercase().replace('\\', "/")
}

/// Alle Wortteile im Titel (Gross/klein egal)?
pub fn titel_hat(f: &Flugzeug, teile: &[&str]) -> bool {
    let t = format!("{} {}", klein(&f.titel), klein(&f.ui_name));
    teile.iter().all(|x| t.contains(&x.to_lowercase()))
}

pub fn pfad_hat(f: &Flugzeug, teil: &str) -> bool {
    klein(&f.pfad).contains(&teil.to_lowercase())
}

// ---- Quellen ---------------------------------------------------------------

/// `L:NAME` oder Standard-SimVar mit Einheit.
pub fn var(id: &str, name: &str, einheit: &str) -> Quelle {
    Quelle::Var { id: id.into(), name: name.into(), einheit: einheit.into(), text: false }
}

/// `L:NAME`, Kennung = Name.
pub fn lvar(name: &str) -> Quelle {
    var(name, name, "Number")
}

pub fn text_var(id: &str, name: &str) -> Quelle {
    Quelle::Var { id: id.into(), name: name.into(), einheit: "string".into(), text: true }
}

pub fn ereignis(id: &str, name: &str) -> Quelle {
    Quelle::Event { id: id.into(), name: name.into() }
}

pub fn dataref(id: &str, name: &str) -> Quelle {
    Quelle::Dataref { id: id.into(), name: name.into(), text: None }
}

pub fn dataref_text(id: &str, name: &str, laenge: u16) -> Quelle {
    Quelle::Dataref { id: id.into(), name: name.into(), text: Some(laenge) }
}

/// PMDG 737 (NG3), Datenblock des SDK.
pub fn pmdg737(id: &str, stelle: u32, typ: Zahltyp) -> Quelle {
    Quelle::Klientdaten { id: id.into(), bereich: "PMDG_NG3_Data".into(), groesse: 916, stelle, typ, laenge: 0 }
}

/// PMDG 777, Datenblock des SDK.
pub fn pmdg777(id: &str, stelle: u32, typ: Zahltyp) -> Quelle {
    Quelle::Klientdaten { id: id.into(), bereich: "PMDG_777X_Data".into(), groesse: 684, stelle, typ, laenge: 0 }
}

pub fn keine_anzeigen() -> Vec<Anzeige> {
    Vec::new()
}

pub fn anzeige(id: &str, art: AnzeigeArt, gruppe: &str, einheit: &str, stellen: u8, de: &str, en: &str, it: &str) -> Anzeige {
    Anzeige {
        id: id.into(),
        name: [("de", de), ("en", en), ("it", it)].into_iter().map(|(s, n)| (s.to_string(), n.to_string())).collect(),
        gruppe: gruppe.into(),
        einheit: einheit.into(),
        stellen,
        art,
    }
}
