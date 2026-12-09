using System;
using System.Collections.Generic;
using System.Globalization;
using System.Linq;
using RossCarlson.Vatsim.Vpilot.Plugins;
using RossCarlson.Vatsim.Vpilot.Plugins.Events;
using RossCarlson.Vatsim.Vpilot.Plugins.Exceptions;

namespace AeroAcars.VpilotBridge
{
    /// <summary>
    /// Herz des Plugins, ohne Pipe und ohne Threads: übersetzt vPilot-Ereignisse
    /// in JSON-Zeilen und JSON-Befehle in IBroker-Aufrufe. So lässt sich alles
    /// mit einem nachgebauten IBroker testen.
    ///
    /// Protokoll (eine JSON-Nachricht je Zeile):
    ///   Befehl  AeroACARS → Plugin: {"id":1,"cmd":"connect","args":{...}}
    ///   Antwort Plugin → AeroACARS: {"id":1,"ok":true} oder
    ///                               {"id":1,"ok":false,"error":{"code":"...","message":"..."}}
    ///   Ereignis Plugin → AeroACARS: {"event":"...","data":{...}}
    /// Frequenzen gehen als ganze kHz hinaus (123.725 MHz → 123725).
    /// </summary>
    public sealed class BridgeCore
    {
        public const int Api = 1;
        public const int MaxLineLength = 64 * 1024;
        public const int MaxTextLength = 2000;

        private readonly IBroker _broker;
        private readonly Action<string> _send;
        private readonly string _pluginVersion;
        private readonly string _vpilotVersion;
        private readonly string _vpilotPath;

        private readonly object _gate = new object();
        private Dictionary<string, object> _network; // null = nicht verbunden
        private readonly Dictionary<string, Dictionary<string, object>> _controllers =
            new Dictionary<string, Dictionary<string, object>>(StringComparer.OrdinalIgnoreCase);

        public BridgeCore(IBroker broker, Action<string> send, string pluginVersion, string vpilotVersion, string vpilotPath = "")
        {
            _broker = broker ?? throw new ArgumentNullException(nameof(broker));
            _send = send ?? throw new ArgumentNullException(nameof(send));
            _pluginVersion = pluginVersion ?? "";
            _vpilotVersion = vpilotVersion ?? "";
            _vpilotPath = vpilotPath ?? "";

            broker.NetworkConnected += OnNetworkConnected;
            broker.NetworkDisconnected += OnNetworkDisconnected;
            broker.SessionEnded += OnSessionEnded;
            broker.PrivateMessageReceived += (s, e) => Emit("private_message", new Dictionary<string, object>
                { ["from"] = e.From ?? "", ["message"] = e.Message ?? "" });
            broker.RadioMessageReceived += (s, e) => Emit("radio_message", new Dictionary<string, object>
                { ["frequencies"] = Khz(e.Frequencies), ["from"] = e.From ?? "", ["message"] = e.Message ?? "" });
            broker.BroadcastMessageReceived += (s, e) => Emit("broadcast_message", new Dictionary<string, object>
                { ["from"] = e.From ?? "", ["message"] = e.Message ?? "" });
            broker.MetarReceived += (s, e) => Emit("metar", new Dictionary<string, object>
                { ["metar"] = e.Metar ?? "" });
            broker.AtisReceived += (s, e) => Emit("atis", new Dictionary<string, object>
                { ["from"] = e.From ?? "", ["lines"] = (e.Lines ?? new List<string>()).Select(l => (object)(l ?? "")).ToList() });
            broker.SelcalAlertReceived += (s, e) => Emit("selcal", new Dictionary<string, object>
                { ["from"] = e.From ?? "", ["frequencies"] = Khz(e.Frequencies) });
            broker.ControllerAdded += OnControllerAdded;
            broker.ControllerDeleted += OnControllerDeleted;
            broker.ControllerFrequencyChanged += OnControllerFrequencyChanged;
            broker.ControllerLocationChanged += OnControllerLocationChanged;
            // AircraftAdded/Updated/Deleted gehen absichtlich nicht hinaus:
            // hoher Takt, und AeroACARS braucht den Fremdverkehr (noch) nicht.
        }

        /// <summary>vPilot-Format (ohne führende 1 und ohne Punkt, 23725) → kHz (123725).</summary>
        public static int ToKhz(int vpilot) => 100000 + vpilot;

        /// <summary>kHz → vPilot-Format; nur für Tests und Gegenproben.</summary>
        public static int FromKhz(int khz) => khz - 100000;

        private static List<object> Khz(int[] freqs) =>
            (freqs ?? new int[0]).Select(f => (object)ToKhz(f)).ToList();

        // ── Verbindung zu AeroACARS ──────────────────────────────────────

        /// <summary>Gleich nach dem Verbinden mit AeroACARS: wer wir sind und
        /// der aktuelle Stand (AeroACARS kann nach vPilot gestartet sein).</summary>
        public void SendHelloAndState()
        {
            Emit("hello", new Dictionary<string, object>
            {
                ["api"] = Api,
                ["plugin_version"] = _pluginVersion,
                ["vpilot_version"] = _vpilotVersion,
                // AeroACARS merkt sich den Pfad, um vPilot später selbst zu starten.
                ["vpilot_path"] = _vpilotPath,
            });
            Emit("state", StateSnapshot());
        }

        public Dictionary<string, object> StateSnapshot()
        {
            lock (_gate)
            {
                return new Dictionary<string, object>
                {
                    ["network"] = _network == null ? null : new Dictionary<string, object>(_network),
                    ["controllers"] = _controllers.Values.Select(c => (object)new Dictionary<string, object>(c)).ToList(),
                };
            }
        }

        // ── Befehle ──────────────────────────────────────────────────────

        /// <summary>Verarbeitet eine eingehende Zeile und liefert die Antwortzeile
        /// (oder null, wenn die Zeile leer war).</summary>
        public string HandleLine(string line)
        {
            if (string.IsNullOrWhiteSpace(line)) return null;
            if (line.Length > MaxLineLength) return Error(null, "line_too_long", "Zeile zu lang");

            Dictionary<string, object> msg;
            try
            {
                msg = MiniJson.Parse(line) as Dictionary<string, object>;
            }
            catch (FormatException ex)
            {
                return Error(null, "bad_json", ex.Message);
            }
            if (msg == null) return Error(null, "bad_json", "Objekt erwartet");

            object id = msg.TryGetValue("id", out var idv) && idv is double d ? (object)(long)d : null;
            if (id == null) return Error(null, "missing_id", "id fehlt");
            string cmd = msg.TryGetValue("cmd", out var c) ? c as string : null;
            var args = msg.TryGetValue("args", out var a) ? a as Dictionary<string, object> : null;
            args = args ?? new Dictionary<string, object>();

            try
            {
                return Dispatch(id, cmd, args);
            }
            catch (AlreadyConnectedException) { return Error(id, "already_connected", "vPilot ist schon verbunden"); }
            catch (SimNotReadyException) { return Error(id, "sim_not_ready", "vPilot ist nicht mit dem Simulator verbunden"); }
            catch (NotConnectedException) { return Error(id, "not_connected", "vPilot ist nicht mit VATSIM verbunden"); }
            catch (NotTransmittingException) { return Error(id, "not_transmitting", "Kein COM auf Senden oder Avionik aus"); }
            catch (ArgumentException ex) { return Error(id, "invalid_value", ex.Message); }
            catch (Exception ex) { return Error(id, "vpilot_error", ex.GetType().Name + ": " + ex.Message); }
        }

        private string Dispatch(object id, string cmd, Dictionary<string, object> args)
        {
            switch (cmd)
            {
                case "ping":
                    return Ok(id, new Dictionary<string, object> { ["api"] = Api });
                case "get_state":
                    return Ok(id, StateSnapshot());
                case "connect":
                {
                    string callsign = Callsign(Str(args, "callsign"));
                    string type = TypeCode(Str(args, "type_code"));
                    // Leer statt null: null lässt vPilots RequestConnect mit einer
                    // NullReferenceException scheitern (am echten vPilot beobachtet,
                    // vermerkt im Handoff-Plugin von sushi.at).
                    string selcal = Selcal(Str(args, "selcal")) ?? string.Empty;
                    _broker.RequestConnect(callsign, type, selcal);
                    return Ok(id, null);
                }
                case "connect_observer":
                    _broker.RequestConnectAsObserver(Callsign(Str(args, "callsign")));
                    return Ok(id, null);
                case "disconnect":
                    _broker.RequestDisconnect();
                    return Ok(id, null);
                case "request_metar":
                    _broker.RequestMetar(Station(Str(args, "station")));
                    return Ok(id, null);
                case "request_atis":
                    _broker.RequestAtis(Callsign(Str(args, "callsign")));
                    return Ok(id, null);
                case "send_private":
                    _broker.SendPrivateMessage(Callsign(Str(args, "to")), Text(Str(args, "message")));
                    return Ok(id, null);
                case "send_radio":
                    _broker.SendRadioMessage(Text(Str(args, "message")));
                    return Ok(id, null);
                case "set_mode_c":
                    if (!(args.TryGetValue("on", out var on) && on is bool b)) throw new ArgumentException("on (bool) fehlt");
                    _broker.SetModeC(b);
                    return Ok(id, null);
                case "squawk_ident":
                    _broker.SquawkIdent();
                    return Ok(id, null);
                // SetPtt ist absichtlich nicht dabei: Ein verlorenes "loslassen"
                // (Absturz, Pipe weg) hielte die Sendetaste dauerhaft gedrückt
                // und blockierte die Frequenz für alle.
                default:
                    return Error(id, "unknown_command", "unbekannter Befehl: " + (cmd ?? "(leer)"));
            }
        }

        // ── Prüfen und Aufbereiten der Eingaben ──────────────────────────

        private static string Str(Dictionary<string, object> args, string key) =>
            args.TryGetValue(key, out var v) ? v as string : null;

        public static string Callsign(string raw)
        {
            string s = (raw ?? "").Trim().ToUpperInvariant();
            if (s.Length < 2 || s.Length > 12 || !s.All(ch => (ch >= 'A' && ch <= 'Z') || (ch >= '0' && ch <= '9') || ch == '_' || ch == '-'))
                throw new ArgumentException("ungültiges Rufzeichen");
            return s;
        }

        public static string TypeCode(string raw)
        {
            string s = (raw ?? "").Trim().ToUpperInvariant();
            if (s.Length < 2 || s.Length > 4 || !s.All(ch => (ch >= 'A' && ch <= 'Z') || (ch >= '0' && ch <= '9')))
                throw new ArgumentException("ungültiger Flugzeugtyp");
            return s;
        }

        public static string Station(string raw)
        {
            string s = (raw ?? "").Trim().ToUpperInvariant();
            if (s.Length != 4 || !s.All(ch => (ch >= 'A' && ch <= 'Z') || (ch >= '0' && ch <= '9')))
                throw new ArgumentException("ungültiger Flughafen");
            return s;
        }

        /// <summary>SELCAL als "AB-CD"; leer → null. Erlaubt sind A–S ohne I, N, O.</summary>
        public static string Selcal(string raw)
        {
            if (string.IsNullOrWhiteSpace(raw)) return null;
            string letters = new string(raw.ToUpperInvariant().Where(ch => ch >= 'A' && ch <= 'Z').ToArray());
            if (letters.Length != 4 || letters.Any(ch => ch > 'S' || ch == 'I' || ch == 'N' || ch == 'O'))
                throw new ArgumentException("ungültiger SELCAL-Code");
            return letters.Substring(0, 2) + "-" + letters.Substring(2);
        }

        public static string Text(string raw)
        {
            string s = (raw ?? "").Replace("\r", " ").Replace("\n", " ").Trim();
            if (s.Length == 0) throw new ArgumentException("leere Nachricht");
            if (s.Length > MaxTextLength) throw new ArgumentException("Nachricht zu lang");
            return s;
        }

        // ── vPilot-Ereignisse ────────────────────────────────────────────

        private void OnNetworkConnected(object sender, NetworkConnectedEventArgs e)
        {
            var data = new Dictionary<string, object>
            {
                ["cid"] = e.Cid ?? "",
                ["callsign"] = e.Callsign ?? "",
                ["type_code"] = e.TypeCode ?? "",
                ["selcal"] = e.SelcalCode ?? "",
                ["observer"] = e.ObserverMode,
            };
            lock (_gate) { _network = data; }
            Emit("network_connected", data);
        }

        private void OnNetworkDisconnected(object sender, EventArgs e)
        {
            lock (_gate) { _network = null; _controllers.Clear(); }
            Emit("network_disconnected", new Dictionary<string, object>());
        }

        private void OnSessionEnded(object sender, EventArgs e)
        {
            lock (_gate) { _network = null; _controllers.Clear(); }
            Emit("session_ended", new Dictionary<string, object>());
        }

        private void OnControllerAdded(object sender, ControllerAddedEventArgs e)
        {
            var c = new Dictionary<string, object>
            {
                ["callsign"] = e.Callsign ?? "",
                ["frequency"] = ToKhz(e.Frequency),
                ["lat"] = e.Latitude,
                ["lon"] = e.Longitude,
            };
            lock (_gate) { _controllers[e.Callsign ?? ""] = c; }
            Emit("controller_added", c);
        }

        private void OnControllerDeleted(object sender, ControllerDeletedEventArgs e)
        {
            lock (_gate) { _controllers.Remove(e.Callsign ?? ""); }
            Emit("controller_deleted", new Dictionary<string, object> { ["callsign"] = e.Callsign ?? "" });
        }

        private void OnControllerFrequencyChanged(object sender, ControllerFrequencyChangedEventArgs e)
        {
            lock (_gate)
            {
                if (_controllers.TryGetValue(e.Callsign ?? "", out var c)) c["frequency"] = ToKhz(e.NewFrequency);
            }
            Emit("controller_frequency_changed", new Dictionary<string, object>
                { ["callsign"] = e.Callsign ?? "", ["frequency"] = ToKhz(e.NewFrequency) });
        }

        private void OnControllerLocationChanged(object sender, ControllerLocationChangedEventArgs e)
        {
            lock (_gate)
            {
                if (_controllers.TryGetValue(e.Callsign ?? "", out var c)) { c["lat"] = e.NewLatitude; c["lon"] = e.NewLongitude; }
            }
            Emit("controller_location_changed", new Dictionary<string, object>
                { ["callsign"] = e.Callsign ?? "", ["lat"] = e.NewLatitude, ["lon"] = e.NewLongitude });
        }

        // ── Ausgabe ──────────────────────────────────────────────────────

        private void Emit(string evt, Dictionary<string, object> data)
        {
            _send(MiniJson.Write(new Dictionary<string, object> { ["event"] = evt, ["data"] = data }));
        }

        private static string Ok(object id, Dictionary<string, object> result)
        {
            var m = new Dictionary<string, object> { ["id"] = id, ["ok"] = true };
            if (result != null) m["result"] = result;
            return MiniJson.Write(m);
        }

        private static string Error(object id, string code, string message) =>
            MiniJson.Write(new Dictionary<string, object>
            {
                ["id"] = id,
                ["ok"] = false,
                ["error"] = new Dictionary<string, object> { ["code"] = code, ["message"] = message ?? "" },
            });
    }
}
