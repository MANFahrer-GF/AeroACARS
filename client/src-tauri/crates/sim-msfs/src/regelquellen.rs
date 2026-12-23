//! Quellen der Regelschicht unter MSFS (`sim_core::regelschicht`): `L:`- und
//! Standard-SimVars, Input-Events (`B:`) und Hersteller-Schnittstellen ueber
//! ClientData. Was gelesen wird, bestimmt das Regelmodul der Generation.
//!
//! Plattformunabhaengig, damit Zuordnung und Ablauf auch auf dem Mac getestet
//! werden; das Verdrahten mit SimConnect steht im Windows-Adapter.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Instant;

use sim_core::regelschicht::{Quelle, Wert};

use crate::eingabe_events::EingabeState;
use crate::zusatz::{ZusatzFeld, ZusatzState, TEXT};

/// Definitions- und Anfragekennungen der ClientData-Bloecke:
/// `KLIENT_BASIS + Platz`. Frei zwischen 304 (Ereignisse) und 1000 (Facility).
pub const KLIENT_BASIS: u32 = 400;
/// So viele verschiedene Bloecke je Verbindung.
pub const KLIENT_MAX: usize = 200;
/// Bereichskennungen, die der Client selbst vergibt (nur fuer Bereiche ohne
/// vorgegebene Kennung).
const BEREICH_BASIS: u32 = 0x4143_0000;

/// Ein ClientData-Block: Bereichsname und Groesse.
pub type Block = (String, u32);

/// Was der Adapter an ClientData-Anfragen tun soll.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct KlientAuftrag {
    /// Anfragen beenden: (Platz, Block).
    pub beenden: Vec<(usize, Block)>,
    /// Bloecke anfordern: (Platz, Block, Definition neu anlegen?).
    pub anfordern: Vec<(usize, Block, bool)>,
}

#[derive(Debug, Default)]
pub struct RegelQuellen {
    liste: Arc<Vec<Quelle>>,
    /// `L:`/`A:` ueber eine eigene Datendefinition.
    pub var: ZusatzState,
    /// Plaetze dieser Verbindung; ein Platz behaelt seinen Block, weil die
    /// Definition in SimConnect bestehen bleibt.
    plaetze: Vec<Block>,
    /// Plaetze, deren Definition steht.
    definiert: BTreeSet<usize>,
    laufend: BTreeSet<usize>,
    /// Vom Simulator abgelehnt; bleibt fuer die Verbindung gesperrt.
    gesperrt: BTreeSet<usize>,
    daten: HashMap<usize, Vec<u8>>,
}

fn ohne_vorsatz<'a>(name: &'a str, vorsatz: &str) -> &'a str {
    name.strip_prefix(vorsatz).unwrap_or(name).trim()
}

impl RegelQuellen {
    /// Die Liste des Regelmoduls uebernehmen. Gleiche Liste = nichts zu tun.
    pub fn setzen(&mut self, liste: &Arc<Vec<Quelle>>, eingaben: &mut EingabeState, jetzt: Instant) {
        if Arc::ptr_eq(liste, &self.liste) || **liste == *self.liste {
            return;
        }
        self.liste = Arc::clone(liste);
        self.var.setzen(
            liste
                .iter()
                .filter_map(|q| match q {
                    Quelle::Var { id, name, einheit, text } => Some(ZusatzFeld {
                        kanal: id.clone(),
                        simvar: ohne_vorsatz(name, "A:").to_string(),
                        einheit: if *text { TEXT.into() } else { einheit.clone() },
                    }),
                    _ => None,
                })
                .collect(),
        );
        eingaben.regel_setzen(
            liste
                .iter()
                .filter_map(|q| match q {
                    Quelle::Event { name, .. } => Some(ohne_vorsatz(name, "B:").to_string()),
                    _ => None,
                })
                .collect(),
            jetzt,
        );
        for b in bloecke(liste) {
            if !self.plaetze.contains(&b) && self.plaetze.len() < KLIENT_MAX {
                self.plaetze.push(b);
            }
        }
    }

    /// Neue Verbindung: Definitionen und Werte sind weg, die Wuensche nicht.
    pub fn neue_verbindung(&mut self) {
        self.var.neue_verbindung();
        self.plaetze = bloecke(&self.liste).into_iter().take(KLIENT_MAX).collect();
        self.definiert.clear();
        self.laufend.clear();
        self.gesperrt.clear();
        self.daten.clear();
    }

    /// Unterschied zwischen gewuenschten und laufenden Anfragen; `None`,
    /// wenn nichts zu tun ist. Der Adapter meldet mit [`Self::angefordert`]
    /// und [`Self::beendet`] zurueck.
    pub fn klient_auftrag(&self) -> Option<KlientAuftrag> {
        let soll: BTreeSet<usize> = bloecke(&self.liste)
            .iter()
            .filter_map(|b| self.plaetze.iter().position(|p| p == b))
            .filter(|p| !self.gesperrt.contains(p))
            .collect();
        if soll == self.laufend {
            return None;
        }
        Some(KlientAuftrag {
            beenden: self.laufend.difference(&soll).map(|p| (*p, self.plaetze[*p].clone())).collect(),
            anfordern: soll
                .difference(&self.laufend)
                .map(|p| (*p, self.plaetze[*p].clone(), !self.definiert.contains(p)))
                .collect(),
        })
    }

    pub fn angefordert(&mut self, platz: usize) {
        self.definiert.insert(platz);
        self.laufend.insert(platz);
    }

    /// Anfordern gescheitert: fuer diese Verbindung nicht noch einmal.
    pub fn gescheitert(&mut self, platz: usize) {
        self.gesperrt.insert(platz);
        self.laufend.remove(&platz);
        self.daten.remove(&platz);
    }

    pub fn beendet(&mut self, platz: usize) {
        self.laufend.remove(&platz);
        self.daten.remove(&platz);
    }

    /// Gehoert diese ClientData-Anfrage zur Regelschicht? Dann ihr Platz.
    pub fn platz(anfrage: u32) -> Option<usize> {
        let p = anfrage.checked_sub(KLIENT_BASIS)? as usize;
        (p < KLIENT_MAX).then_some(p)
    }

    /// Einen Block uebernehmen; kuerzere als bestellt gelten nicht.
    pub fn klient_einlesen(&mut self, platz: usize, bytes: Vec<u8>) {
        let Some((_, groesse)) = self.plaetze.get(platz) else { return };
        if self.laufend.contains(&platz) && bytes.len() >= *groesse as usize {
            self.daten.insert(platz, bytes);
        }
    }

    /// Werte aller Quellen, die der Simulator schon geliefert hat.
    pub fn werte(&self, eingaben: &EingabeState) -> BTreeMap<String, Wert> {
        let mut aus: BTreeMap<String, Wert> = self.var.alle_werte().map(|(k, v)| (k.to_string(), v.clone())).collect();
        for q in self.liste.iter() {
            let (id, w) = match q {
                Quelle::Event { id, name } => {
                    let n = ohne_vorsatz(name, "B:");
                    let w = eingaben.werte().get(n).map(|z| Wert::Zahl(*z));
                    (id, w.or_else(|| eingaben.texte().get(n).cloned().map(Wert::Text)))
                }
                Quelle::Klientdaten { id, bereich, groesse, stelle, typ, laenge } => {
                    let platz = self.plaetze.iter().position(|(n, g)| n == bereich && g == groesse);
                    let block = platz.and_then(|p| self.daten.get(&p));
                    (id, block.and_then(|b| typ.lesen(b, *stelle, *laenge)))
                }
                _ => continue,
            };
            if let Some(w) = w {
                aus.insert(id.clone(), w);
            }
        }
        aus
    }
}

fn bloecke(liste: &[Quelle]) -> Vec<Block> {
    let mut v: Vec<Block> = Vec::new();
    for q in liste {
        if let Quelle::Klientdaten { bereich, groesse, .. } = q {
            let b = (bereich.clone(), *groesse);
            if !v.contains(&b) {
                v.push(b);
            }
        }
    }
    v
}

/// Kennung, unter der ein ClientData-Bereich angemeldet wird: bei PMDG die
/// aus dem SDK, sonst eine eigene. `vergeben` ist die Zahl der schon
/// angemeldeten Bereiche.
pub fn bereich_kennung(name: &str, vergeben: usize) -> u32 {
    match name {
        crate::pmdg::ng3::PMDG_NG3_DATA_NAME => crate::pmdg::ng3::PMDG_NG3_DATA_ID,
        crate::pmdg::x777::PMDG_777X_DATA_NAME => crate::pmdg::x777::PMDG_777X_DATA_ID,
        _ => BEREICH_BASIS + vergeben as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eingabe_events::tests::{abo, liste as event_liste};
    use sim_core::regelschicht::Zahltyp;

    fn var(id: &str, name: &str) -> Quelle {
        Quelle::Var { id: id.into(), name: name.into(), einheit: "Number".into(), text: false }
    }
    fn block(id: &str, bereich: &str, groesse: u32, stelle: u32) -> Quelle {
        Quelle::Klientdaten { id: id.into(), bereich: bereich.into(), groesse, stelle, typ: Zahltyp::U8, laenge: 0 }
    }

    #[test]
    fn alle_drei_quellen_liefern() {
        let t = Instant::now() - std::time::Duration::from_secs(60);
        let mut e = EingabeState::default();
        let mut r = RegelQuellen::default();
        let l = Arc::new(vec![
            var("a", "L:NEU_A"),
            var("s", "A:SIM ON GROUND"),
            Quelle::Event { id: "e".into(), name: "B:NEUES_EVENT".into() },
            block("k", "HERSTELLER_DATEN", 4, 2),
        ]);
        r.setzen(&l, &mut e, t);
        // L:/A:
        let reg = r.var.zu_registrieren();
        assert_eq!(reg.iter().map(|(_, f)| f.simvar.as_str()).collect::<Vec<_>>(), vec!["L:NEU_A", "SIM ON GROUND"]);
        r.var.registriert(vec![0, 1], vec![(1, 0), (2, 1)], t);
        r.var.einlesen(&[3.0f64, 1.0].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>(), Instant::now());
        // B:
        let req = e.aufzaehlung_starten(t).expect("neues Event loest die Aufzaehlung aus");
        let abos = e.liste_aufnehmen(&event_liste(req, 0, 1, &[("NEUES_EVENT", 77, 0), ("ANDERES", 78, 0)]), t).unwrap();
        assert_eq!(abos.neu.iter().map(|(h, _, _)| *h).collect::<Vec<_>>(), vec![77]);
        e.abo_aufnehmen(&abo(77, 5.0));
        // ClientData
        let auf = r.klient_auftrag().unwrap();
        assert_eq!(auf.anfordern, vec![(0, ("HERSTELLER_DATEN".to_string(), 4), true)]);
        r.angefordert(0);
        assert_eq!(r.klient_auftrag(), None);
        r.klient_einlesen(0, vec![1, 2, 3]);
        assert!(!r.werte(&e).contains_key("k"), "zu kurzer Block");
        r.klient_einlesen(0, vec![1, 2, 9, 4]);
        let w = r.werte(&e);
        assert_eq!(w, [("a", 3.0), ("s", 1.0), ("e", 5.0), ("k", 9.0)].into_iter().map(|(k, v)| (k.to_string(), Wert::Zahl(v))).collect());

        // Flugzeug weg: alles abgemeldet, keine alten Werte.
        r.setzen(&Arc::new(Vec::new()), &mut e, t);
        assert_eq!(r.klient_auftrag().unwrap().beenden, vec![(0, ("HERSTELLER_DATEN".to_string(), 4))]);
        r.beendet(0);
        assert!(r.werte(&e).is_empty());
        assert_eq!(e.abmelden_nehmen(), vec![77]);
        // Zurueck: Die Definition steht noch und wird nicht doppelt gefuellt.
        r.setzen(&l, &mut e, t);
        assert_eq!(r.klient_auftrag().unwrap().anfordern, vec![(0, ("HERSTELLER_DATEN".to_string(), 4), false)]);
        r.neue_verbindung();
        assert!(r.klient_auftrag().unwrap().anfordern[0].2, "neue Verbindung: Definition neu");
    }

    #[test]
    fn abgelehnter_block_wird_nicht_endlos_angefordert() {
        let mut e = EingabeState::default();
        let mut r = RegelQuellen::default();
        r.setzen(&Arc::new(vec![block("k", "X", 4, 0), block("m", "Y", 4, 0)]), &mut e, Instant::now());
        r.gescheitert(0);
        r.angefordert(1);
        assert_eq!(r.klient_auftrag(), None);
    }

    #[test]
    fn pmdg_behaelt_seine_kennung() {
        assert_eq!(bereich_kennung("PMDG_NG3_Data", 3), crate::pmdg::ng3::PMDG_NG3_DATA_ID);
        assert_eq!(bereich_kennung("ANDERE", 3), BEREICH_BASIS + 3);
        assert_eq!(RegelQuellen::platz(KLIENT_BASIS + 5), Some(5));
        assert_eq!((RegelQuellen::platz(100), RegelQuellen::platz(1000)), (None, None));
    }
}
