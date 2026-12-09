/*
 * AeroACARS im Tablet von MSFS 2024 (EFB).
 *
 * Die App zeigt die KOMPLETTE AeroACARS-Oberflaeche. Gerendert wird sie
 * nicht hier (der Sim-Renderer ist dafuer zu alt), sondern von AeroACARS
 * selbst in einem unsichtbaren Fenster; das Tablet zeigt nur das Bild und
 * schickt Eingaben zurueck (Client: remote/sim_tablet.rs, remote/sim_bild.rs,
 * nur 127.0.0.1, ohne PIN).
 *
 * Regeln aus dem HUD-Panel (gleicher Renderer): nur ASCII in eigenen Texten,
 * jeder Abruf mit eigener Zeitschranke (Abrufe koennen haengen statt zu
 * scheitern).
 *
 * Vertrag mit dem EFB: wie die kompilierte App-Basisklasse des SDK
 * (window.EFB_API.use, _install, render, Lebenszyklus der Ansicht).
 */
(function () {
    "use strict";

    if (typeof msfssdk === "undefined" || typeof EFB_API === "undefined") {
        return;
    }

    var VERSION = "1.0.0";
    var WURZEL = "coui://html_ui/efb_ui/efb_apps/AeroACARSEfbApp";
    /* Muss zu SIM_TABLET_PORT im Client passen (remote/sim_tablet.rs). */
    var BASIS = "http://127.0.0.1:47848";
    var ZEITSCHRANKE_MS = 3000;
    var ZUSTAND_MS = 1000;
    var FEHLER_PAUSE_MS = 1000;
    /* 204 = kein neues Bild binnen 1,5 s: gleich wieder fragen. */
    var LEER_PAUSE_MS = 100;
    var BEWEGT_MS = 50;
    var ZIEH_MS = 16;
    var RAD_MS = 50;
    /* Scrollen fuehlte sich im Test (09.12.) zu langsam an. */
    var RAD_FAKTOR = 3;

    var FSComponent = msfssdk.FSComponent;
    var DisplayComponent = msfssdk.DisplayComponent;
    var Subject = msfssdk.Subject;

    var BootMode = { COLD: 0, WARM: 1, HOT: 2 };
    var SuspendMode = { SLEEP: 0, TERMINATE: 1 };

    /* Hinweise in der Sprache des Sims (nur ASCII, siehe oben). */
    var TEXTE = {
        de: {
            verbinden: "AeroACARS wird verbunden ...",
            fehlt: "AeroACARS auf diesem PC nicht erreichbar. Laeuft das Programm?",
            alt: "Diese Tablet-App passt nicht zu AeroACARS {v}. Bitte die Tablet-App aus demselben Release neu installieren."
        },
        en: {
            verbinden: "Connecting to AeroACARS ...",
            fehlt: "AeroACARS is not reachable on this PC. Is it running?",
            alt: "This tablet app does not match AeroACARS {v}. Please reinstall the tablet app from the same release."
        },
        it: {
            verbinden: "Connessione ad AeroACARS ...",
            fehlt: "AeroACARS non raggiungibile su questo PC. Il programma e avviato?",
            alt: "Questa app per tablet non corrisponde ad AeroACARS {v}. Reinstalla l'app dalla stessa release."
        }
    };
    function texteFuer(sprache) {
        var k = String(sprache || "").toLowerCase().slice(0, 2);
        return TEXTE[k] || TEXTE.en;
    }
    var T = texteFuer(typeof navigator !== "undefined" ? navigator.language : "");

    var SONDERTASTEN = {
        Backspace: 1, Tab: 1, Enter: 1, Escape: 1, Delete: 1,
        ArrowLeft: 1, ArrowUp: 1, ArrowRight: 1, ArrowDown: 1
    };

    var cssGeladen = false;
    function cssLaden() {
        if (cssGeladen) return;
        cssGeladen = true;
        try {
            EFB_API.loadCss(WURZEL + "/AeroACARSEfbApp.css").catch(function () {});
        } catch (e) {}
    }

    function zufall() {
        return Math.random().toString(36).slice(2) + Date.now().toString(36);
    }

    /* Abruf mit eigener Zeitschranke: in diesem Renderer kann ein Abruf
       haengen, ohne je zu scheitern. */
    function abrufen(url, optionen) {
        return new Promise(function (ok, fehler) {
            var fertig = false;
            var wecker = setTimeout(function () {
                if (fertig) return;
                fertig = true;
                fehler(new Error("zeit"));
            }, ZEITSCHRANKE_MS);
            try {
                fetch(url, optionen).then(function (r) {
                    if (fertig) return;
                    fertig = true;
                    clearTimeout(wecker);
                    ok(r);
                }, function (e) {
                    if (fertig) return;
                    fertig = true;
                    clearTimeout(wecker);
                    fehler(e);
                });
            } catch (e) {
                fertig = true;
                clearTimeout(wecker);
                fehler(e);
            }
        });
    }

    /* Eine Eingabe an AeroACARS. `text/plain` + `no-cors`: einfache Anfrage
       ohne Preflight; die Antwort braucht das Tablet nicht. Streng der Reihe
       nach: kaeme Loslassen vor der letzten Bewegung an, zoege der
       Notizblock einen Strich weiter. */
    var kette = Promise.resolve();
    function senden(eingabe) {
        var rumpf = JSON.stringify(eingabe);
        kette = kette.then(function () {
            return abrufen(BASIS + "/sim/eingabe", {
                method: "POST",
                mode: "no-cors",
                headers: { "Content-Type": "text/plain" },
                body: rumpf
            }).catch(function () {});
        });
    }

    /*
     * Die App wird NICHT hier gerendert: AeroACARS zeichnet sie in einem
     * unsichtbaren eigenen Fenster (Client: remote/sim_bild.rs) und liefert
     * fortlaufend Bilder. Diese Ansicht zeigt nur das Bild und schickt
     * Klicks, Scrollen und Tasten zurueck.
     */
    class AeroACARSEfbAnsicht extends DisplayComponent {
        constructor() {
            super(...arguments);
            this.wurzelRef = FSComponent.createRef();
            this.sitzung = zufall();
            this.guid = "aeroacars-" + zufall();
            this.bilder = [];
            this.vorne = 0;
            this.hinweis = null;
            this.feld = null;
            this.laeuft = false;
            this.zerstoert = false;
            this.bildDa = false;
            this.erreichbar = true;
            /* Bildschluessel von AeroACARS (je Programmlauf neu) und die
               Kennung des Laufs, an der ein Neustart zu erkennen ist. */
            this.schluessel = null;
            this.lauf = null;
            this.holtSchluessel = false;
            this.zaehler = 0;
            this.bildWecker = null;
            this.zustandWecker = null;
            this.radWecker = null;
            this.radSumme = 0;
            this.radPunkt = null;
            this.bewegtWecker = null;
            this.bewegtPunkt = null;
            this.bewegtGedrueckt = false;
            this.groesse = "";
            this.tippen = false;
            this.druck = null;
        }

        render() {
            return FSComponent.buildComponent("div", { class: "aa-efb-wurzel", ref: this.wurzelRef });
        }

        onAfterRender(node) {
            super.onAfterRender(node);
            cssLaden();
            var wurzel = this.wurzelRef.instance;
            var self = this;

            /* Zwei Bilder uebereinander. Das naechste laedt OBEN mit 1 %
               Deckkraft: so malt der Sim-Renderer es schon (und dekodiert
               es), bevor es gezeigt wird. Erst danach wird es voll
               sichtbar. Ein Bild, das erst beim Zeigen dekodiert wird,
               blitzt leer auf (Flackern, gemessen 09.12.); eine
               Zeichenflaeche zeigt Aenderungen im EFB gar nicht an. */
            for (var i = 0; i < 2; i++) {
                var b = document.createElement("img");
                b.className = "aa-efb-bild";
                b.setAttribute("draggable", "false");
                b.style.opacity = i === 0 ? "1" : "0.01";
                b.style.zIndex = i === 0 ? "1" : "2";
                b.onload = (function (nr) { return function () { self.bildGeladen(nr); }; })(i);
                b.onerror = (function (nr) { return function () { self.bildFehler(nr); }; })(i);
                wurzel.appendChild(b);
                this.bilder.push(b);
            }

            /* Unsichtbares Feld: nimmt die Tastatur auf, solange in der App
               ein Textfeld aktiv ist (siehe tippenSetzen). */
            this.feld = document.createElement("input");
            this.feld.className = "aa-efb-feld";
            this.feld.setAttribute("type", "text");
            this.feld.addEventListener("keydown", function (e) { self.taste(e); });
            this.feld.addEventListener("input", function () { self.textEingabe(); });
            wurzel.appendChild(this.feld);

            this.hinweis = document.createElement("div");
            this.hinweis.className = "aa-efb-hinweis";
            wurzel.appendChild(this.hinweis);
            this.hinweisZeigen(T.verbinden);

            wurzel.addEventListener("mousedown", function (e) { self.maus("runter", e); });
            wurzel.addEventListener("mousemove", function (e) { self.maus("bewegt", e); });
            wurzel.addEventListener("mouseup", function (e) { self.maus("hoch", e); });
            wurzel.addEventListener("mouseleave", function (e) { self.maus("weg", e); });
            wurzel.addEventListener("wheel", function (e) { self.rad(e); });

            this.starten();
        }

        hinweisZeigen(text) {
            if (!this.hinweis) return;
            this.hinweis.textContent = text;
            this.hinweis.style.display = "";
        }

        hinweisWeg() {
            if (this.hinweis) this.hinweis.style.display = "none";
        }

        starten() {
            if (this.laeuft || this.zerstoert || !this.bilder.length) return;
            this.laeuft = true;
            this.groesseMelden();
            this.naechstesBild();
            this.zustandHolen();
        }

        anhalten() {
            this.laeuft = false;
            if (this.bildWecker) clearTimeout(this.bildWecker);
            if (this.zustandWecker) clearTimeout(this.zustandWecker);
            this.bildWecker = null;
            this.zustandWecker = null;
            if (this.bewegtWecker) clearTimeout(this.bewegtWecker);
            this.bewegtWecker = null;
            this.tippenSetzen(false);
        }

        /* Langes Abfragen: der Client antwortet, sobald ein neues Bild da ist
           (spaetestens nach 1,5 s mit dem alten). Dann gleich das naechste. */
        /* Laedt immer in das hintere (= obere, fast durchsichtige) Bild. */
        naechstesBild() {
            if (!this.laeuft) return;
            if (!this.schluessel) {
                this.schluesselHolen();
                return;
            }
            this.zaehler += 1;
            this.bilder[1 - this.vorne].src = BASIS + "/sim/bild?s=" + this.sitzung +
                "&k=" + this.schluessel + "&n=" + this.zaehler;
        }

        /* Ohne Schluessel liefert AeroACARS kein Bild (eine fremde Webseite
           soll das unsichtbare Fenster nicht am Leben halten koennen). */
        schluesselHolen() {
            var self = this;
            if (this.holtSchluessel) return;
            this.holtSchluessel = true;
            abrufen(BASIS + "/sim/schluessel", { cache: "no-store" })
                .then(function (r) { return r.json(); })
                .then(function (j) {
                    if (j && typeof j.k === "string" && j.k) self.schluessel = j.k;
                }, function () {})
                .then(function () {
                    self.holtSchluessel = false;
                    if (!self.laeuft) return;
                    if (self.schluessel) {
                        self.naechstesBild();
                    } else {
                        self.bildWecker = setTimeout(function () {
                            self.bildWecker = null;
                            self.naechstesBild();
                        }, FEHLER_PAUSE_MS);
                    }
                });
        }

        bildGeladen(nr) {
            var self = this;
            if (nr === this.vorne) return;
            /* Zwei Bildschirmbilder warten: dann ist es sicher gemalt. */
            requestAnimationFrame(function () {
                requestAnimationFrame(function () {
                    if (!self.laeuft) return;
                    var neu = self.bilder[nr];
                    var alt = self.bilder[1 - nr];
                    neu.style.opacity = "1";
                    alt.style.opacity = "0.01";
                    alt.style.zIndex = "2";
                    neu.style.zIndex = "1";
                    self.vorne = nr;
                    if (!self.bildDa) {
                        self.bildDa = true;
                        if (self.erreichbar) self.hinweisWeg();
                    }
                    self.naechstesBild();
                });
            });
        }

        /* Fehler oder 204 (kein neues Bild): kurz warten, wieder fragen.
           Laeuft AeroACARS nicht, meldet das zustandHolen. */
        bildFehler(nr) {
            var self = this;
            if (!this.laeuft || nr === this.vorne) return;
            this.bildWecker = setTimeout(function () {
                self.bildWecker = null;
                self.naechstesBild();
            }, this.erreichbar ? LEER_PAUSE_MS : FEHLER_PAUSE_MS);
        }

        /* Laeuft AeroACARS, und ist in der App gerade ein Textfeld aktiv? */
        zustandHolen() {
            var self = this;
            if (!this.laeuft) return;
            this.groesseMelden();
            abrufen(BASIS + "/sim/zustand", { cache: "no-store" })
                .then(function (r) { return r.json(); })
                .then(function (z) {
                    self.erreichbar = true;
                    /* Neuer Programmlauf: alter Schluessel gilt nicht mehr. */
                    if (z && z.lauf && self.lauf && z.lauf !== self.lauf) self.schluessel = null;
                    if (z && z.lauf) self.lauf = z.lauf;
                    /* Zeichnet AeroACARS in anderer Groesse (z. B. nach einem
                       Neustart), Groesse neu melden. */
                    if (z && z.w && z.h && self.groesse && self.groesse !== z.w + "x" + z.h) {
                        self.groesse = "";
                        self.groesseMelden();
                    }
                    /* Ohne Bild: passt die App nicht zur Version von
                       AeroACARS, das sagen statt ewig "wird verbunden". */
                    var fremd = z && typeof z.v === "string" && z.v !== VERSION;
                    if (self.bildDa) self.hinweisWeg();
                    else self.hinweisZeigen(fremd ? T.alt.replace("{v}", z.v) : T.verbinden);
                    self.tippenSetzen(!!(z && z.tippen));
                }, function () {
                    self.erreichbar = false;
                    self.tippenSetzen(false);
                    self.hinweisZeigen(T.fehlt);
                })
                .then(function () {
                    if (!self.laeuft) return;
                    self.zustandWecker = setTimeout(function () { self.zustandHolen(); }, ZUSTAND_MS);
                });
        }

        /* Die App wird in genau der Groesse gezeichnet, die das Tablet hat. */
        groesseMelden() {
            var wurzel = this.wurzelRef.instance;
            if (!wurzel) return;
            this.unterKopfzeile(wurzel);
            var w = Math.round(wurzel.clientWidth);
            var h = Math.round(wurzel.clientHeight);
            if (w < 100 || h < 100) return;
            var g = w + "x" + h;
            if (g === this.groesse) return;
            this.groesse = g;
            senden({ a: "groesse", w: w, h: h });
        }

        /* Die Kopfzeile des EFB (Datum, Uhrzeit) liegt ueber dem oberen
           Rand jeder App. Die App beginnt darunter; gemessen statt fest,
           weil das EFB je nach Einstellung anders skaliert. */
        unterKopfzeile(wurzel) {
            var kopf = document.querySelector(".efb-header");
            var rahmen = wurzel.parentElement;
            if (!kopf || !rahmen || rahmen.getBoundingClientRect().height <= 0) return;
            var abstand = Math.round(kopf.getBoundingClientRect().bottom - rahmen.getBoundingClientRect().top);
            if (abstand < 0 || abstand > 120) abstand = 0;
            var oben = abstand + "px";
            if (wurzel.style.top !== oben) wurzel.style.top = oben;
        }

        punkt(e) {
            var r = this.bilder[0].getBoundingClientRect();
            if (r.width <= 0 || r.height <= 0) return null;
            var x = (e.clientX - r.left) / r.width;
            var y = (e.clientY - r.top) / r.height;
            if (x < 0 || x > 1 || y < 0 || y > 1) return null;
            return { x: x, y: y };
        }

        /* Die Maus geht 1:1 durch: Druecken, Ziehen (mit gehaltener
           Taste), Loslassen. So schreibt der Notizblock, die Karte laesst
           sich verschieben und Regler bewegen. Gescrollt wird mit dem Rad. */
        maus(art, e) {
            var p = this.punkt(e);
            var self = this;
            /* Nur die linke Taste: mit der rechten sieht man sich im Cockpit
               um, das darf in der App keinen Klick ausloesen. */
            if ((art === "runter" || art === "hoch") && e.button !== 0) return;
            if (art === "runter") {
                if (!p) return;
                this.bewegtLeeren();
                this.druck = p;
                senden({ a: "druck", x: p.x, y: p.y });
                return;
            }
            if (art === "bewegt") {
                if (!p) return;
                if (this.druck) this.druck = p;
                this.bewegtMelden(p, !!this.druck);
                return;
            }
            if (art === "hoch" || art === "weg") {
                var d = this.druck;
                this.druck = null;
                if (!d) return;
                var q = (art === "hoch" && p) ? p : d;
                this.bewegtLeeren();
                senden({ a: "los", x: q.x, y: q.y });
                setTimeout(function () { self.zustandSofort(); }, 250);
            }
        }

        /* Gebuendelt: die letzte Lage zaehlt. Beim Ziehen haeufiger, damit
           Striche im Notizblock rund werden. */
        bewegtMelden(p, gedrueckt) {
            var self = this;
            this.bewegtPunkt = p;
            this.bewegtGedrueckt = gedrueckt;
            if (this.bewegtWecker) return;
            this.bewegtWecker = setTimeout(function () {
                self.bewegtWecker = null;
                self.bewegtSenden();
            }, gedrueckt ? ZIEH_MS : BEWEGT_MS);
        }

        bewegtSenden() {
            var q = this.bewegtPunkt;
            this.bewegtPunkt = null;
            if (q) senden({ a: "bewegt", x: q.x, y: q.y, g: !!this.bewegtGedrueckt });
        }

        /* Ausstehende Bewegung sofort schicken (vor Druecken/Loslassen),
           damit die Reihenfolge stimmt. */
        bewegtLeeren() {
            if (this.bewegtWecker) {
                clearTimeout(this.bewegtWecker);
                this.bewegtWecker = null;
            }
            this.bewegtSenden();
        }

        rad(e) {
            var p = this.punkt(e);
            if (!p) return;
            var dy = e.deltaY;
            if (e.deltaMode === 1) dy *= 40;
            else if (e.deltaMode === 2) dy *= 400;
            this.radSammeln(p, dy * RAD_FAKTOR);
            if (e.preventDefault) e.preventDefault();
        }

        radSammeln(p, dy) {
            var self = this;
            this.radSumme += dy;
            this.radPunkt = p;
            if (this.radWecker) return;
            this.radWecker = setTimeout(function () {
                self.radWecker = null;
                var summe = Math.max(-4000, Math.min(4000, self.radSumme));
                self.radSumme = 0;
                if (summe !== 0 && self.radPunkt) {
                    senden({ a: "rad", x: self.radPunkt.x, y: self.radPunkt.y, dy: summe });
                }
            }, RAD_MS);
        }

        /* Nach einem Klick sofort nachsehen, ob ein Textfeld aktiv wurde. */
        zustandSofort() {
            var self = this;
            if (!this.laeuft) return;
            abrufen(BASIS + "/sim/zustand", { cache: "no-store" })
                .then(function (r) { return r.json(); })
                .then(function (z) { self.tippenSetzen(!!(z && z.tippen)); }, function () {});
        }

        /* Tastatur vom Sim holen bzw. zurueckgeben. Ohne FOCUS_INPUT_FIELD
           steuern Tasten das Flugzeug statt das Textfeld. */
        tippenSetzen(an) {
            if (an === this.tippen) return;
            this.tippen = an;
            var coherent = typeof Coherent !== "undefined" && Coherent.trigger;
            if (an) {
                if (this.feld) {
                    this.feld.value = "";
                    try { this.feld.focus(); } catch (e) {}
                }
                if (coherent) Coherent.trigger("FOCUS_INPUT_FIELD", this.guid, "", "", "", false);
            } else {
                if (this.feld) {
                    try { this.feld.blur(); } catch (e) {}
                }
                if (coherent) Coherent.trigger("UNFOCUS_INPUT_FIELD", this.guid);
            }
        }

        taste(e) {
            if (!this.tippen) return;
            if (SONDERTASTEN[e.key]) {
                senden({ a: "taste", k: e.key });
                if (e.preventDefault) e.preventDefault();
                var self = this;
                if (e.key === "Enter" || e.key === "Escape" || e.key === "Tab") {
                    setTimeout(function () { self.zustandSofort(); }, 250);
                }
            }
        }

        textEingabe() {
            if (!this.feld) return;
            var t = this.feld.value;
            this.feld.value = "";
            if (t && this.tippen) senden({ a: "text", t: t });
        }

        onOpen() { cssLaden(); this.starten(); }
        onClose() { this.anhalten(); }
        onPause() { this.anhalten(); }
        onResume() { this.starten(); }
        onUpdate() {}
        routeGamepadInteractionEvent() {}

        destroy() {
            this.zerstoert = true;
            this.anhalten();
            for (var i = 0; i < this.bilder.length; i++) {
                this.bilder[i].onload = null;
                this.bilder[i].onerror = null;
                this.bilder[i].src = "";
            }
            super.destroy();
        }
    }

    class AeroACARSEfbApp {
        constructor() {
            this._isInstalled = false;
            this._isReady = false;
            this._favoriteIndex = -1;
            this.available = Subject.create(true);
            this.BootMode = BootMode.HOT;
            this.SuspendMode = SuspendMode.SLEEP;
            this.options = {};
        }

        get internalName() { return "AeroACARSEfbApp"; }
        get name() { return "AeroACARS"; }
        get icon() { return WURZEL + "/Assets/app-icon.svg"; }
        get isReady() { return this._isReady; }
        get favoriteIndex() { return this._favoriteIndex; }
        set favoriteIndex(v) { this._favoriteIndex = v; }
        get compatibleAircraftModels() { return undefined; }
        getVersion() { return VERSION; }

        _install(context) {
            if (this._isInstalled) return Promise.reject("App already installed.");
            this._isInstalled = true;
            this.bus = context.bus;
            this.options = context.options || {};
            if (typeof context.favoriteIndex === "number") this._favoriteIndex = context.favoriteIndex;
            cssLaden();
            this._isReady = true;
            if (typeof Coherent !== "undefined" && Coherent.trigger) {
                Coherent.trigger("EFB_APP_INSTALLED", this.name, this.internalName);
            }
            return Promise.resolve();
        }

        render() {
            return FSComponent.buildComponent(AeroACARSEfbAnsicht, { bus: this.bus });
        }
    }

    EFB_API.use(AeroACARSEfbApp, { isSearchable: true, isFavoritable: true });
})();
