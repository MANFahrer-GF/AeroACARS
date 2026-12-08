/*
 * AeroACARS im Tablet von MSFS 2024 (EFB).
 *
 * Die App zeigt die KOMPLETTE AeroACARS-Oberflaeche: dieselbe Seite, die die
 * LAN-Bruecke an ein echtes Tablet ausliefert, hier von der festen Adresse
 * des Sim-Tablets (Client: remote/sim_tablet.rs, nur 127.0.0.1, ohne PIN).
 * Diese Datei ist nur der Rahmen: sie meldet die App beim EFB an und legt
 * einen iframe auf die Seite.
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
    var APP_URL = "http://127.0.0.1:47848/";
    var NEUER_VERSUCH_MS = 3000;
    var ZEITSCHRANKE_MS = 3000;

    var FSComponent = msfssdk.FSComponent;
    var DisplayComponent = msfssdk.DisplayComponent;
    var Subject = msfssdk.Subject;

    var BootMode = { COLD: 0, WARM: 1, HOT: 2 };
    var SuspendMode = { SLEEP: 0, TERMINATE: 1 };

    var cssGeladen = false;
    function cssLaden() {
        if (cssGeladen) return;
        cssGeladen = true;
        try {
            EFB_API.loadCss(WURZEL + "/AeroACARSEfbApp.css").catch(function () {});
        } catch (e) {}
    }

    /* Laeuft AeroACARS? `no-cors`: die Antwort bleibt undurchsichtig, es
       zaehlt nur, dass der Server antwortet. Eigene Zeitschranke, weil ein
       Abruf in diesem Renderer haengen kann, ohne je zu scheitern. */
    function erreichbar() {
        return new Promise(function (ok) {
            var fertig = false;
            var wecker = setTimeout(function () {
                if (fertig) return;
                fertig = true;
                ok(false);
            }, ZEITSCHRANKE_MS);
            function ende(wert) {
                if (fertig) return;
                fertig = true;
                clearTimeout(wecker);
                ok(wert);
            }
            try {
                fetch(APP_URL + "index.html", { mode: "no-cors", cache: "no-store" }).then(
                    function () { ende(true); },
                    function () { ende(false); }
                );
            } catch (e) {
                ende(false);
            }
        });
    }

    class AeroACARSEfbAnsicht extends DisplayComponent {
        constructor() {
            super(...arguments);
            this.wurzelRef = FSComponent.createRef();
            this.hinweis = null;
            this.rahmen = null;
            this.wecker = null;
            this.prueftGerade = false;
            this.zerstoert = false;
        }

        render() {
            return FSComponent.buildComponent("div", { class: "aa-efb-wurzel", ref: this.wurzelRef });
        }

        onAfterRender(node) {
            super.onAfterRender(node);
            cssLaden();
            this.hinweisZeigen("AeroACARS wird verbunden ...");
            this.pruefen();
        }

        hinweisZeigen(text) {
            var wurzel = this.wurzelRef.instance;
            if (!wurzel) return;
            if (!this.hinweis) {
                this.hinweis = document.createElement("div");
                this.hinweis.className = "aa-efb-hinweis";
                wurzel.appendChild(this.hinweis);
            }
            this.hinweis.textContent = text;
            this.hinweis.style.display = "";
        }

        pruefen() {
            if (this.rahmen || this.prueftGerade || this.zerstoert) return;
            this.prueftGerade = true;
            if (this.wecker) {
                clearTimeout(this.wecker);
                this.wecker = null;
            }
            var self = this;
            erreichbar().then(function (ok) {
                self.prueftGerade = false;
                if (self.zerstoert) return;
                if (ok) {
                    self.rahmenZeigen();
                } else {
                    self.hinweisZeigen(
                        "AeroACARS auf diesem PC nicht erreichbar. Laeuft das Programm? Neuer Versuch in 3 s ..."
                    );
                    self.wecker = setTimeout(function () { self.pruefen(); }, NEUER_VERSUCH_MS);
                }
            });
        }

        rahmenZeigen() {
            var wurzel = this.wurzelRef.instance;
            if (!wurzel || this.rahmen) return;
            var f = document.createElement("iframe");
            f.className = "aa-efb-rahmen";
            f.setAttribute("frameBorder", "0");
            f.src = APP_URL;
            wurzel.appendChild(f);
            this.rahmen = f;
            if (this.hinweis) this.hinweis.style.display = "none";
        }

        onOpen() { cssLaden(); this.pruefen(); }
        onClose() {}
        onPause() {}
        onResume() { this.pruefen(); }
        onUpdate() {}
        routeGamepadInteractionEvent() {}

        destroy() {
            this.zerstoert = true;
            if (this.wecker) clearTimeout(this.wecker);
            this.wecker = null;
            if (this.rahmen && this.rahmen.parentNode) this.rahmen.parentNode.removeChild(this.rahmen);
            this.rahmen = null;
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
