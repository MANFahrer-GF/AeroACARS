//! Zusatzwerte fuer den Telemetrie-Monitor (v1.8) und Quellen der
//! Regelschicht (`sim_core::regelschicht`).
//!
//! Eigene RREF-Abos ab Index [`ZUSATZ_INDEX_BASE`] — weit ueber dem Katalog
//! (0..~63) und den Profil-Proben (10 000+), damit ein Zusatzpaket nie als
//! Katalogwert oder Probe gedeutet wird. Die Abos bestehen nur, solange der
//! Monitor offen ist; die Feldliste kommt aus der App.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::time::{Duration, Instant};

use sim_core::regelschicht::{text_bis_null, Quelle, Wert};

/// Erster RREF-Index der Zusatzwerte.
pub const ZUSATZ_INDEX_BASE: i32 = 20_000;
/// Rate der Zusatzabos. Schnell genug fuer Diagramme, halb so viel Last
/// wie der 50-Hz-Katalog.
pub const ZUSATZ_HZ: i32 = 20;

/// Ein Abo: Kennung und DataRef. Monitor und Regelschicht teilen sich den
/// Nummernbereich, damit es nur einen Weg durch RREF und Plugin gibt.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Feld {
    regel: bool,
    id: String,
    dataref: String,
    /// Regelschicht, Byte-Feld als Text: Stelle dieses Bytes; `None` beim
    /// ganzen Wert.
    byte: Option<u16>,
}

#[derive(Debug, Default)]
pub struct ZusatzAbos {
    monitor: Vec<(String, String)>,
    regeln: Vec<Quelle>,
    /// Erst Monitor, dann Regeln.
    felder: Vec<Feld>,
    /// RREF-Index je Feld. Ein Feld behaelt ihn, solange es in der Liste
    /// steht; ein frei gewordener kommt nie wieder. X-Plane sendet nach dem
    /// Umbestellen noch alte Pakete, und die nennen nur den Index.
    index: Vec<i32>,
    /// Index → Stelle in `felder`.
    stelle: HashMap<i32, usize>,
    vergeben: i32,
    /// f64, damit Werte des Plugins (Protokoll 2) ihre Genauigkeit behalten.
    werte: Vec<Option<Wert>>,
    /// Steigt bei jeder Aenderung der Liste; der Empfangsthread vergleicht
    /// sie mit dem Stand, den er abonniert hat.
    pub generation: u64,
}

impl ZusatzAbos {
    /// Neue Liste des Monitors setzen. `true`, wenn sie sich geaendert hat.
    pub fn setzen(&mut self, felder: Vec<(String, String)>) -> bool {
        if felder == self.monitor {
            return false;
        }
        self.monitor = felder;
        self.neu_legen();
        true
    }

    /// Quellen der Regelschicht setzen (nur `Dataref` zaehlt hier).
    pub fn regeln_setzen(&mut self, quellen: &[Quelle]) -> bool {
        if quellen == self.regeln {
            return false;
        }
        self.regeln = quellen.to_vec();
        self.neu_legen();
        true
    }

    /// Liste neu aufbauen. Werte bleiben, wo es denselben DataRef in
    /// derselben Liste weiter gibt: Oeffnet der Pilot den Monitor, duerfen
    /// die Regeln nicht kurz ohne Werte dastehen.
    fn neu_legen(&mut self) {
        let mut neu: Vec<Feld> = self
            .monitor
            .iter()
            .map(|(k, d)| Feld { regel: false, id: k.clone(), dataref: d.clone(), byte: None })
            .collect();
        for q in &self.regeln {
            let Quelle::Dataref { id, name, text } = q else { continue };
            // Das Plugin liefert ein Byte-Feld als Text unter seinem Namen,
            // RREF nur Byte fuer Byte (`name[i]`) — beides anfordern.
            neu.push(Feld { regel: true, id: id.clone(), dataref: name.clone(), byte: None });
            for i in 0..text.unwrap_or(0) {
                neu.push(Feld { regel: true, id: id.clone(), dataref: format!("{name}[{i}]"), byte: Some(i) });
            }
        }
        let mut alt: HashMap<Feld, (i32, Option<Wert>)> = std::mem::take(&mut self.felder)
            .into_iter()
            .zip(std::mem::take(&mut self.index).into_iter().zip(std::mem::take(&mut self.werte)))
            .collect();
        for f in &neu {
            let (index, wert) = alt.remove(f).unwrap_or_else(|| {
                self.vergeben += 1;
                (ZUSATZ_INDEX_BASE + self.vergeben - 1, None)
            });
            self.index.push(index);
            self.werte.push(wert);
        }
        self.stelle = self.index.iter().enumerate().map(|(i, x)| (*x, i)).collect();
        self.felder = neu;
        self.generation += 1;
    }

    /// DataRefs mit ihrem RREF-Index, wie sie abonniert werden.
    pub fn abos(&self) -> Vec<(i32, String)> {
        self.index.iter().zip(&self.felder).map(|(i, f)| (*i, f.dataref.clone())).collect()
    }

    /// Ein empfangenes Paket einsortieren. `false`, wenn der Index nicht zu
    /// den Zusatzwerten gehoert.
    pub fn empfangen(&mut self, index: i32, wert: f32) -> bool {
        if index < ZUSATZ_INDEX_BASE {
            return false;
        }
        if let Some(slot) = self.stelle.get(&index).and_then(|i| self.werte.get_mut(*i)) {
            *slot = wert.is_finite().then_some(Wert::Zahl(f64::from(wert)));
        }
        true
    }

    /// Nur die DataRefs, in Listenreihenfolge — das Plugin-Abo (Protokoll 2)
    /// meldet Status und Werte mit dieser Position.
    pub fn datarefs(&self) -> Vec<String> {
        self.felder.iter().map(|f| f.dataref.clone()).collect()
    }

    /// Wert vom Plugin an Position `pos`. `dataref` ist der Name, auf den
    /// sich die Position bezieht: stimmt er nicht mehr (Liste inzwischen
    /// geaendert), wird nichts geschrieben. `None` = fehlt/kein Wert.
    pub fn plugin_wert(&mut self, pos: usize, dataref: &str, wert: Option<Wert>) {
        if self.felder.get(pos).is_some_and(|f| f.dataref == dataref) {
            if let Some(slot) = self.werte.get_mut(pos) {
                *slot = wert.filter(|w| !matches!(w, Wert::Zahl(x) if !x.is_finite()));
            }
        }
    }

    /// Verbindung verloren: alte Werte nicht weiter als aktuell zeigen.
    pub fn leeren(&mut self) {
        for v in &mut self.werte {
            *v = None;
        }
    }

    /// Zahlen des Monitors.
    pub fn werte(&self) -> Vec<(String, f64)> {
        self.paare(false)
            .filter_map(|(f, v)| match v {
                Wert::Zahl(z) => Some((f.id.clone(), *z)),
                _ => None,
            })
            .collect()
    }

    fn paare(&self, regel: bool) -> impl Iterator<Item = (&Feld, &Wert)> {
        self.felder.iter().zip(&self.werte).filter_map(move |(f, v)| v.as_ref().filter(|_| f.regel == regel).map(|v| (f, v)))
    }

    /// Werte der Regelschicht: Kennung → Wert.
    pub fn regel_werte(&self) -> BTreeMap<String, Wert> {
        let mut aus = BTreeMap::new();
        let mut bytes: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
        for (f, v) in self.paare(true) {
            match (f.byte, v) {
                (None, v) => {
                    aus.insert(f.id.clone(), v.clone());
                }
                // Lueckenlos von vorn, sonst verrutscht der Text.
                (Some(i), Wert::Zahl(z)) => {
                    let b = bytes.entry(&f.id).or_default();
                    if b.len() == usize::from(i) {
                        b.push(*z as i64 as u8);
                    }
                }
                _ => {}
            }
        }
        for (id, b) in bytes {
            let schon_text = matches!(aus.get(id), Some(Wert::Text(_)));
            if !schon_text {
                aus.insert(id.to_string(), Wert::Text(text_bis_null(&b)));
            }
        }
        aus
    }

    /// Grundnamen der Regel-Datarefs (ohne Index) mit ihrer Kennung.
    pub fn regel_namen(&self) -> Vec<(String, String)> {
        self.felder
            .iter()
            .filter(|f| f.regel && f.byte.is_none())
            .map(|f| (f.id.clone(), crate::adapter::grundname(&f.dataref).to_string()))
            .collect()
    }
}

/// Abos je Schub und Abstand der Schuebe: X-Plane verarbeitet nur etwa 140
/// je Bild, der Rest ginge verloren.
const SCHUB: usize = 40;
const SCHUB_ABSTAND: Duration = Duration::from_millis(30);

/// Was der Empfangsfaden abonniert hat und noch senden muss. Er sendet je
/// Durchlauf hoechstens einen Schub, damit eine lange Liste nie den Empfang
/// der Flugdaten aufhaelt.
#[derive(Debug, Default)]
pub(crate) struct RrefSender {
    abonniert: Vec<(i32, String)>,
    offen: VecDeque<(i32, i32, String)>,
    letzter: Option<Instant>,
}

impl RrefSender {
    /// Auf `neu` umstellen; was gleich bleibt, laeuft ungestoert weiter.
    pub(crate) fn umstellen(&mut self, neu: Vec<(i32, String)>) {
        let (alt_index, neu_index): (HashMap<i32, &str>, HashMap<i32, &str>) =
            (self.abonniert.iter().map(|(i, d)| (*i, d.as_str())).collect(), neu.iter().map(|(i, d)| (*i, d.as_str())).collect());
        let weg = self.abonniert.iter().filter(|(i, _)| !neu_index.contains_key(i)).map(|(i, d)| (0, *i, d.clone()));
        let dazu = neu.iter().filter(|(i, _)| !alt_index.contains_key(i)).map(|(i, d)| (ZUSATZ_HZ, *i, d.clone()));
        let auftraege: Vec<_> = weg.chain(dazu).collect();
        self.offen.extend(auftraege);
        self.abonniert = neu;
    }

    /// Alles noch einmal bestellen (X-Plane neu gestartet). Offene
    /// Abbestellungen gehen trotzdem hinaus.
    pub(crate) fn wiederholen(&mut self) {
        self.offen.retain(|(hz, ..)| *hz == 0);
        self.offen.extend(self.abonniert.iter().map(|(i, d)| (ZUSATZ_HZ, *i, d.clone())));
    }

    /// Beim Beenden: alles, was X-Plane noch senden koennte, auch noch nicht
    /// hinausgegangene Abbestellungen.
    pub(crate) fn abbestellen(self) -> Vec<(i32, String)> {
        let offen = self.offen.into_iter().filter(|(hz, ..)| *hz == 0).map(|(_, i, d)| (i, d));
        offen.chain(self.abonniert).collect()
    }

    /// Der naechste Schub: (Hz, Index, Dataref); leer, solange der Abstand
    /// nicht um ist.
    pub(crate) fn schub(&mut self, jetzt: Instant) -> Vec<(i32, i32, String)> {
        if self.offen.is_empty() || self.letzter.is_some_and(|t| jetzt.duration_since(t) < SCHUB_ABSTAND) {
            return Vec::new();
        }
        self.letzter = Some(jetzt);
        self.offen.drain(..self.offen.len().min(SCHUB)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Index, unter dem ein Dataref gerade abonniert ist.
    fn idx(z: &ZusatzAbos, dataref: &str) -> i32 {
        z.abos().into_iter().find(|(_, d)| d == dataref).unwrap().0
    }

    /// Nachzuegler nach alter Belegung treffen nie ein anderes Feld: Monitor
    /// auf und zu, Regeln wechseln, dasselbe Feld neu geladen.
    #[test]
    fn nachzuegler_treffen_kein_fremdes_feld() {
        let mut z = ZusatzAbos::default();
        z.setzen(liste());
        z.regeln_setzen(&[regel("apu", "addon/apu", None), regel("rauch", "addon/rauch", None)]);
        let alt = z.abos();
        let apu = idx(&z, "addon/apu");
        z.empfangen(apu, 0.0);
        z.setzen(Vec::new());
        assert_eq!(idx(&z, "addon/apu"), apu, "bleibt, wo es ist");
        for (i, d) in &alt {
            if d.starts_with("sim/") {
                z.empfangen(*i, 5.25);
            }
        }
        assert_eq!(z.regel_werte(), BTreeMap::from([("apu".to_string(), Wert::Zahl(0.0))]));
        // Naechstes Flugzeug: andere Quellen, danach wieder dieselben.
        z.regeln_setzen(&[regel("tuer", "addon/tuer", None)]);
        z.setzen(liste());
        z.regeln_setzen(&[]);
        z.regeln_setzen(&[regel("apu", "addon/apu", None)]);
        for (i, _) in &alt {
            z.empfangen(*i, 9.0);
        }
        assert!(z.regel_werte().is_empty() && z.werte().is_empty());
        z.empfangen(idx(&z, "addon/apu"), 1.0);
        assert_eq!(z.regel_werte()["apu"], Wert::Zahl(1.0));
    }

    #[test]
    fn beenden_bestellt_auch_offene_abbestellungen_ab() {
        let mut s = RrefSender { abonniert: vec![(1, "a".into()), (2, "b".into())], ..Default::default() };
        s.umstellen(vec![(2, "b".into()), (3, "c".into())]);
        assert_eq!(s.abbestellen(), vec![(1, "a".into()), (2, "b".into()), (3, "c".into())]);
    }

    /// Lange Listen gehen in Schueben hinaus, Unveraendertes gar nicht.
    #[test]
    fn sender_schickt_schuebe_und_nur_aenderungen() {
        let a = |von: i32, bis: i32| (von..bis).map(|i| (i, format!("d{i}"))).collect::<Vec<_>>();
        let mut s = RrefSender::default();
        let mut t = Instant::now();
        s.umstellen(a(0, 100));
        assert_eq!(s.schub(t).len(), SCHUB);
        assert!(s.schub(t).is_empty(), "Abstand");
        t += SCHUB_ABSTAND;
        assert_eq!(s.schub(t).len(), SCHUB);
        t += SCHUB_ABSTAND;
        assert_eq!(s.schub(t).len(), 20);
        s.umstellen(a(1, 101));
        t += SCHUB_ABSTAND;
        assert_eq!(s.schub(t), vec![(0, 0, "d0".into()), (ZUSATZ_HZ, 100, "d100".into())]);
        s.umstellen(a(2, 101));
        s.wiederholen();
        t += SCHUB_ABSTAND;
        let schub = s.schub(t);
        assert_eq!((schub.len(), &schub[0]), (SCHUB, &(0, 1, "d1".to_string())), "Abbestellung geht nicht verloren");
        s.umstellen(Vec::new());
        let mut letzte = HashMap::new();
        for _ in 0..10 {
            t += SCHUB_ABSTAND;
            letzte.extend(s.schub(t).into_iter().map(|(hz, i, _)| (i, hz)));
        }
        assert!(letzte.len() == 99 && letzte.values().all(|hz| *hz == 0), "am Ende ist alles abbestellt");
    }

    fn liste() -> Vec<(String, String)> {
        vec![
            ("aoa".into(), "sim/flightmodel/position/alpha".into()),
            (
                "n2_1".into(),
                "sim/cockpit2/engine/indicators/N2_percent[0]".into(),
            ),
        ]
    }

    #[test]
    fn indizes_liegen_ueber_katalog_und_proben() {
        let mut z = ZusatzAbos::default();
        z.setzen(liste());
        let abos = z.abos();
        assert_eq!(abos[0].0, ZUSATZ_INDEX_BASE);
        assert_eq!(abos[1].0, ZUSATZ_INDEX_BASE + 1);
        assert!(ZUSATZ_INDEX_BASE > 10_000 + 1_000, "Abstand zu den Proben");
    }

    #[test]
    fn werte_landen_beim_kanal() {
        let mut z = ZusatzAbos::default();
        z.setzen(liste());
        assert!(z.empfangen(ZUSATZ_INDEX_BASE + 1, 81.5));
        assert!(z.empfangen(ZUSATZ_INDEX_BASE, 5.25));
        assert_eq!(z.werte(), vec![("aoa".into(), 5.25), ("n2_1".into(), 81.5)]);
    }

    #[test]
    fn fremde_indizes_werden_nicht_angenommen() {
        let mut z = ZusatzAbos::default();
        z.setzen(liste());
        assert!(!z.empfangen(5, 1.0));
        assert!(!z.empfangen(10_001, 1.0));
        // Im Bereich, aber hinter der Liste (altes Abo nach Verkleinerung).
        assert!(z.empfangen(ZUSATZ_INDEX_BASE + 50, 1.0));
        assert!(z.werte().is_empty());
    }

    #[test]
    fn generation_nur_bei_aenderung() {
        let mut z = ZusatzAbos::default();
        assert!(z.setzen(liste()));
        let g = z.generation;
        assert!(!z.setzen(liste()));
        assert_eq!(z.generation, g);
        assert!(z.setzen(Vec::new()));
        assert!(z.abos().is_empty());
    }

    /// Protokoll 2: Werte mit voller Genauigkeit; eine Position, deren
    /// DataRef inzwischen ein anderer ist, wird nicht beschrieben.
    #[test]
    fn plugin_werte_nur_zum_passenden_namen() {
        let mut z = ZusatzAbos::default();
        z.setzen(liste());
        assert_eq!(
            z.datarefs(),
            vec![
                "sim/flightmodel/position/alpha".to_string(),
                "sim/cockpit2/engine/indicators/N2_percent[0]".to_string()
            ]
        );
        z.plugin_wert(0, "sim/flightmodel/position/alpha", Some(Wert::Zahl(5.123_456_789)));
        z.plugin_wert(1, "sim/anderer/name", Some(Wert::Zahl(1.0)));
        assert_eq!(z.werte(), vec![("aoa".into(), 5.123_456_789)]);
        z.plugin_wert(0, "sim/flightmodel/position/alpha", None);
        assert!(z.werte().is_empty());
        z.plugin_wert(9, "sim/flightmodel/position/alpha", Some(Wert::Zahl(1.0)));
    }

    #[test]
    fn leeren_und_nicht_endliche_werte() {
        let mut z = ZusatzAbos::default();
        z.setzen(liste());
        z.empfangen(ZUSATZ_INDEX_BASE, f32::NAN);
        z.empfangen(ZUSATZ_INDEX_BASE + 1, 3.0);
        assert_eq!(z.werte().len(), 1);
        z.leeren();
        assert!(z.werte().is_empty());
    }

    fn regel(id: &str, name: &str, text: Option<u16>) -> Quelle {
        Quelle::Dataref { id: id.into(), name: name.into(), text }
    }

    /// Monitor auf und zu: Die Regeln behalten ihre Werte und bekommen neue
    /// am richtigen Platz.
    #[test]
    fn monitor_stoert_die_regeln_nicht() {
        let mut z = ZusatzAbos::default();
        assert!(z.regeln_setzen(&[regel("apu", "addon/apu", None)]));
        assert!(!z.regeln_setzen(&[regel("apu", "addon/apu", None)]));
        z.empfangen(ZUSATZ_INDEX_BASE, 1.0);
        assert!(z.werte().is_empty(), "Regelwerte sind keine Monitorwerte");
        z.setzen(liste());
        assert_eq!(z.regel_werte().get("apu"), Some(&Wert::Zahl(1.0)));
        z.empfangen(idx(&z, "addon/apu"), 2.0);
        z.empfangen(idx(&z, "sim/flightmodel/position/alpha"), 7.0);
        assert_eq!(z.werte(), vec![("aoa".into(), 7.0)]);
        assert_eq!(z.regel_werte().get("apu"), Some(&Wert::Zahl(2.0)));
        z.setzen(Vec::new());
        assert_eq!(z.regel_werte().get("apu"), Some(&Wert::Zahl(2.0)));
        assert_eq!(z.datarefs(), vec!["addon/apu"]);
    }

    /// Text kommt vom Plugin am Stueck, ueber RREF Byte fuer Byte.
    #[test]
    fn text_ueber_plugin_und_rref() {
        let mut z = ZusatzAbos::default();
        z.regeln_setzen(&[regel("fma", "addon/fma", Some(5))]);
        assert_eq!(z.abos().len(), 6);
        z.empfangen(ZUSATZ_INDEX_BASE, 65.0);
        for (i, b) in b"ALT\0".iter().enumerate() {
            z.empfangen(ZUSATZ_INDEX_BASE + 1 + i as i32, f32::from(*b));
        }
        assert_eq!(z.regel_werte().get("fma"), Some(&Wert::Text("ALT".into())));
        z.plugin_wert(0, "addon/fma", Some(Wert::Text("VNAV PTH".into())));
        assert_eq!(z.regel_werte().get("fma"), Some(&Wert::Text("VNAV PTH".into())));
    }
}
