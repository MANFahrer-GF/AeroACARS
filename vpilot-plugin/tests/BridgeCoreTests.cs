using System;
using System.Collections.Generic;
using System.IO;
using System.IO.Pipes;
using System.Linq;
using System.Text;
using System.Threading;
using AeroAcars.VpilotBridge;
using RossCarlson.Vatsim.Vpilot.Plugins;
using RossCarlson.Vatsim.Vpilot.Plugins.Events;
using RossCarlson.Vatsim.Vpilot.Plugins.Exceptions;
using Xunit;

namespace AeroAcars.VpilotBridge.Tests
{
    /// <summary>Nachgebauter vPilot: merkt sich Aufrufe, kann Ereignisse auslösen
    /// und auf Wunsch die echten vPilot-Ausnahmen werfen.</summary>
#pragma warning disable CS0067 // nicht alle Ereignisse der Attrappe werden ausgelöst
    public sealed class FakeBroker : IBroker
    {
        public readonly List<string> Calls = new List<string>();
        public Exception ThrowOnNext;

        private void Call(string s)
        {
            Calls.Add(s);
            if (ThrowOnNext != null) { var e = ThrowOnNext; ThrowOnNext = null; throw e; }
        }

        public event EventHandler SessionEnded;
        public event EventHandler<NetworkConnectedEventArgs> NetworkConnected;
        public event EventHandler NetworkDisconnected;
        public event EventHandler<PrivateMessageReceivedEventArgs> PrivateMessageReceived;
        public event EventHandler<RadioMessageReceivedEventArgs> RadioMessageReceived;
        public event EventHandler<BroadcastMessageReceivedEventArgs> BroadcastMessageReceived;
        public event EventHandler<MetarReceivedEventArgs> MetarReceived;
        public event EventHandler<AtisReceivedEventArgs> AtisReceived;
        public event EventHandler<ControllerAddedEventArgs> ControllerAdded;
        public event EventHandler<ControllerDeletedEventArgs> ControllerDeleted;
        public event EventHandler<ControllerFrequencyChangedEventArgs> ControllerFrequencyChanged;
        public event EventHandler<ControllerLocationChangedEventArgs> ControllerLocationChanged;
        public event EventHandler<SelcalAlertReceivedEventArgs> SelcalAlertReceived;
        public event EventHandler<AircraftAddedEventArgs> AircraftAdded;
        public event EventHandler<AircraftUpdatedEventArgs> AircraftUpdated;
        public event EventHandler<AircraftDeletedEventArgs> AircraftDeleted;

        public void RequestConnect(string callsign, string typeCode, string selcalCode) =>
            Call($"connect|{callsign}|{typeCode}|{(selcalCode == null ? "<null>" : selcalCode)}");
        public void RequestConnectAsObserver(string callsign) => Call("observer|" + callsign);
        public void RequestDisconnect() => Call("disconnect");
        public void RequestMetar(string station) => Call("metar|" + station);
        public void RequestAtis(string callsign) => Call("atis|" + callsign);
        public void SendPrivateMessage(string to, string message) => Call($"pm|{to}|{message}");
        public void SendRadioMessage(string message) => Call("radio|" + message);
        public void PostDebugMessage(string message) { }
        public void SetModeC(bool modeC) => Call("modec|" + modeC);
        public void SquawkIdent() => Call("ident");
        public void SetPtt(bool pressed) => Call("ptt|" + pressed);

        public void RaiseConnected() => NetworkConnected?.Invoke(this, new NetworkConnectedEventArgs("1234567", "GAF123", "B738", "AB-CD", false));
        public void RaiseDisconnected() => NetworkDisconnected?.Invoke(this, EventArgs.Empty);
        public void RaiseSessionEnded() => SessionEnded?.Invoke(this, EventArgs.Empty);
        public void RaisePrivate(string from, string msg) => PrivateMessageReceived?.Invoke(this, new PrivateMessageReceivedEventArgs(from, msg));
        public void RaiseRadio(int[] f, string from, string msg) => RadioMessageReceived?.Invoke(this, new RadioMessageReceivedEventArgs(f, from, msg));
        public void RaiseMetar(string m) => MetarReceived?.Invoke(this, new MetarReceivedEventArgs(m));
        public void RaiseAtis(string from, List<string> lines) => AtisReceived?.Invoke(this, new AtisReceivedEventArgs(from, lines));
        public void RaiseControllerAdded(string cs, int f) => ControllerAdded?.Invoke(this, new ControllerAddedEventArgs(cs, f, 50.03, 8.57));
        public void RaiseControllerDeleted(string cs) => ControllerDeleted?.Invoke(this, new ControllerDeletedEventArgs(cs));
        public void RaiseControllerFreq(string cs, int f) => ControllerFrequencyChanged?.Invoke(this, new ControllerFrequencyChangedEventArgs(cs, f));
        public void RaiseSelcal(int[] f, string from) => SelcalAlertReceived?.Invoke(this, new SelcalAlertReceivedEventArgs(f, from));
        public void RaiseAircraftAdded() => AircraftAdded?.Invoke(this, new AircraftAddedEventArgs("DLH1", "A320", 0, 0, 0, 0, 0, 0, 0, 0));
    }

    public class BridgeCoreTests
    {
        private readonly FakeBroker _broker = new FakeBroker();
        private readonly List<string> _sent = new List<string>();
        private readonly BridgeCore _core;

        public BridgeCoreTests()
        {
            _core = new BridgeCore(_broker, l => { lock (_sent) _sent.Add(l); }, "1.0.0", "3.12.1.0");
        }

        private static Dictionary<string, object> J(string line) => (Dictionary<string, object>)MiniJson.Parse(line);
        private Dictionary<string, object> Cmd(string json) => J(_core.HandleLine(json));
        private static string ErrCode(Dictionary<string, object> r) => (string)((Dictionary<string, object>)r["error"])["code"];
        private Dictionary<string, object> LastEvent(string name) =>
            _sent.Select(J).Last(m => (string)m["event"] == name);

        [Fact]
        public void Connect_passes_normalized_values_and_empty_selcal_not_null()
        {
            var r = Cmd("{\"id\":1,\"cmd\":\"connect\",\"args\":{\"callsign\":\" gaf123 \",\"type_code\":\"b738\"}}");
            Assert.Equal(true, r["ok"]);
            Assert.Equal(1.0, Convert.ToDouble(r["id"]));
            Assert.Equal("connect|GAF123|B738|", _broker.Calls.Single());
        }

        [Fact]
        public void Connect_formats_selcal()
        {
            Cmd("{\"id\":2,\"cmd\":\"connect\",\"args\":{\"callsign\":\"GAF1\",\"type_code\":\"A20N\",\"selcal\":\"abcd\"}}");
            Assert.Equal("connect|GAF1|A20N|AB-CD", _broker.Calls.Single());
        }

        [Theory]
        [InlineData("{\"id\":3,\"cmd\":\"connect\",\"args\":{\"callsign\":\"G\",\"type_code\":\"B738\"}}")]
        [InlineData("{\"id\":3,\"cmd\":\"connect\",\"args\":{\"callsign\":\"GAF1\",\"type_code\":\"B7378\"}}")]
        [InlineData("{\"id\":3,\"cmd\":\"connect\",\"args\":{\"callsign\":\"GAF 1\",\"type_code\":\"B738\"}}")]
        [InlineData("{\"id\":3,\"cmd\":\"connect\",\"args\":{\"callsign\":\"GAF1\",\"type_code\":\"B738\",\"selcal\":\"ABIO\"}}")]
        [InlineData("{\"id\":3,\"cmd\":\"connect\",\"args\":{\"type_code\":\"B738\"}}")]
        public void Connect_rejects_invalid_values_without_calling_vpilot(string json)
        {
            var r = Cmd(json);
            Assert.Equal(false, r["ok"]);
            Assert.Equal("invalid_value", ErrCode(r));
            Assert.Empty(_broker.Calls);
        }

        [Fact]
        public void Vpilot_exceptions_become_fixed_codes()
        {
            var cases = new (Exception ex, string code)[]
            {
                (new AlreadyConnectedException(), "already_connected"),
                (new SimNotReadyException(), "sim_not_ready"),
                (new NotConnectedException(), "not_connected"),
                (new NotTransmittingException(), "not_transmitting"),
                (new InvalidOperationException("x"), "vpilot_error"),
            };
            foreach (var (ex, code) in cases)
            {
                _broker.ThrowOnNext = ex;
                var r = Cmd("{\"id\":4,\"cmd\":\"send_radio\",\"args\":{\"message\":\"hello\"}}");
                Assert.Equal(code, ErrCode(r));
            }
        }

        [Fact]
        public void All_commands_reach_vpilot()
        {
            Cmd("{\"id\":1,\"cmd\":\"connect_observer\",\"args\":{\"callsign\":\"gaf_obs\"}}");
            Cmd("{\"id\":2,\"cmd\":\"disconnect\"}");
            Cmd("{\"id\":3,\"cmd\":\"request_metar\",\"args\":{\"station\":\"eddf\"}}");
            Cmd("{\"id\":4,\"cmd\":\"request_atis\",\"args\":{\"callsign\":\"EDDF_ATIS\"}}");
            Cmd("{\"id\":5,\"cmd\":\"send_private\",\"args\":{\"to\":\"EDGG_CTR\",\"message\":\"Servus\\nzweite Zeile\"}}");
            Cmd("{\"id\":6,\"cmd\":\"send_radio\",\"args\":{\"message\":\"ready\"}}");
            Cmd("{\"id\":7,\"cmd\":\"set_mode_c\",\"args\":{\"on\":true}}");
            Cmd("{\"id\":8,\"cmd\":\"squawk_ident\"}");
            Assert.Equal(new[]
            {
                "observer|GAF_OBS", "disconnect", "metar|EDDF", "atis|EDDF_ATIS",
                "pm|EDGG_CTR|Servus zweite Zeile", "radio|ready", "modec|True", "ident",
            }, _broker.Calls);
        }

        [Fact]
        public void Ptt_is_not_exposed()
        {
            var r = Cmd("{\"id\":9,\"cmd\":\"set_ptt\",\"args\":{\"pressed\":true}}");
            Assert.Equal("unknown_command", ErrCode(r));
            Assert.Empty(_broker.Calls);
        }

        [Theory]
        [InlineData("nicht json", "bad_json")]
        [InlineData("[1,2]", "bad_json")]
        [InlineData("{\"cmd\":\"ping\"}", "missing_id")]
        [InlineData("{\"id\":1,\"cmd\":\"set_mode_c\",\"args\":{}}", "invalid_value")]
        [InlineData("{\"id\":1,\"cmd\":\"send_radio\",\"args\":{\"message\":\"   \"}}", "invalid_value")]
        public void Bad_input_gives_error_and_no_call(string line, string code)
        {
            Assert.Equal(code, ErrCode(J(_core.HandleLine(line))));
            Assert.Empty(_broker.Calls);
        }

        [Fact]
        public void Overlong_line_and_text_are_rejected()
        {
            Assert.Equal("line_too_long", ErrCode(J(_core.HandleLine(new string('x', BridgeCore.MaxLineLength + 1)))));
            var r = Cmd("{\"id\":1,\"cmd\":\"send_radio\",\"args\":{\"message\":\"" + new string('a', BridgeCore.MaxTextLength + 1) + "\"}}");
            Assert.Equal("invalid_value", ErrCode(r));
        }

        [Fact]
        public void Empty_line_gives_no_answer()
        {
            Assert.Null(_core.HandleLine("   "));
        }

        [Fact]
        public void Frequencies_go_out_as_khz()
        {
            _broker.RaiseRadio(new[] { 23725, 18005 }, "EDDF_TWR", "GAF123 cleared");
            var data = (Dictionary<string, object>)LastEvent("radio_message")["data"];
            Assert.Equal(new object[] { 123725.0, 118005.0 }, ((List<object>)data["frequencies"]).ToArray());
            Assert.Equal(123725, BridgeCore.ToKhz(23725));
            Assert.Equal(23725, BridgeCore.FromKhz(123725));
        }

        [Fact]
        public void Messages_metar_atis_selcal_are_forwarded()
        {
            _broker.RaisePrivate("EDGG_CTR", "contact me");
            _broker.RaiseMetar("EDDF 081250Z 25010KT CAVOK 05/01 Q1018");
            _broker.RaiseAtis("EDDF_ATIS", new List<string> { "Information B", "RWY 25C" });
            _broker.RaiseSelcal(new[] { 27900 }, "SHANWICK");
            Assert.Equal("contact me", ((Dictionary<string, object>)LastEvent("private_message")["data"])["message"]);
            Assert.StartsWith("EDDF 081250Z", (string)((Dictionary<string, object>)LastEvent("metar")["data"])["metar"]);
            Assert.Equal(2, ((List<object>)((Dictionary<string, object>)LastEvent("atis")["data"])["lines"]).Count);
            Assert.Equal("SHANWICK", ((Dictionary<string, object>)LastEvent("selcal")["data"])["from"]);
        }

        [Fact]
        public void Traffic_events_are_not_forwarded()
        {
            _broker.RaiseAircraftAdded();
            Assert.Empty(_sent);
        }

        [Fact]
        public void State_tracks_network_and_controllers()
        {
            _broker.RaiseConnected();
            _broker.RaiseControllerAdded("EDDF_TWR", 19905);
            _broker.RaiseControllerAdded("EDGG_CTR", 35125);
            _broker.RaiseControllerFreq("EDDF_TWR", 24155);
            _broker.RaiseControllerDeleted("EDGG_CTR");

            var st = _core.StateSnapshot();
            var net = (Dictionary<string, object>)st["network"];
            Assert.Equal("GAF123", net["callsign"]);
            var ctrls = (List<object>)st["controllers"];
            var twr = (Dictionary<string, object>)ctrls.Single();
            Assert.Equal("EDDF_TWR", twr["callsign"]);
            Assert.Equal(124155, twr["frequency"]);

            _broker.RaiseDisconnected();
            st = _core.StateSnapshot();
            Assert.Null(st["network"]);
            Assert.Empty((List<object>)st["controllers"]);
        }

        [Fact]
        public void Session_end_clears_state_and_is_announced()
        {
            _broker.RaiseConnected();
            _broker.RaiseSessionEnded();
            Assert.Null(_core.StateSnapshot()["network"]);
            Assert.NotNull(LastEvent("session_ended"));
        }

        [Fact]
        public void Hello_then_state_on_link_up()
        {
            _broker.RaiseConnected();
            _sent.Clear();
            _core.SendHelloAndState();
            var hello = J(_sent[0]);
            Assert.Equal("hello", hello["event"]);
            Assert.Equal(1.0, ((Dictionary<string, object>)hello["data"])["api"]);
            var state = J(_sent[1]);
            Assert.Equal("state", state["event"]);
            Assert.NotNull(((Dictionary<string, object>)state["data"])["network"]);
        }
    }

    public class MiniJsonTests
    {
        [Fact]
        public void Roundtrip_with_escapes_stays_one_line()
        {
            var obj = new Dictionary<string, object>
            {
                ["s"] = "a\"b\\c\nd\u2028e\u0001",
                ["n"] = 1.5,
                ["b"] = true,
                ["z"] = null,
                ["l"] = new List<object> { 1, "x" },
            };
            string line = MiniJson.Write(obj);
            Assert.DoesNotContain('\n', line);
            Assert.DoesNotContain('\u2028', line);
            var back = (Dictionary<string, object>)MiniJson.Parse(line);
            Assert.Equal(obj["s"], back["s"]);
            Assert.Equal(1.5, back["n"]);
            Assert.Equal(true, back["b"]);
            Assert.Null(back["z"]);
        }

        [Theory]
        [InlineData("{\"a\":1")]
        [InlineData("{\"a\" 1}")]
        [InlineData("\"offen")]
        [InlineData("{} x")]
        [InlineData("tru")]
        public void Rejects_broken_input(string s)
        {
            Assert.Throws<FormatException>(() => MiniJson.Parse(s));
        }

        [Fact]
        public void Rejects_deep_nesting()
        {
            Assert.Throws<FormatException>(() => MiniJson.Parse(new string('[', 100) + new string(']', 100)));
        }

        [Fact]
        public void Parses_unicode_escape()
        {
            Assert.Equal("Ä", MiniJson.Parse("\"\\u00c4\""));
        }
    }

    /// <summary>Echte Pipe: AeroACARS-Seite als Server, Plugin-Seite als Client.</summary>
    public class PipeLinkTests
    {
        [Fact]
        public async System.Threading.Tasks.Task Connects_says_hello_answers_commands_and_reconnects()
        {
            var broker = new FakeBroker();
            BridgeCore core = null;
            var link = new PipeLink(l => core.HandleLine(l), () => core.SendHelloAndState(), _ => { });
            core = new BridgeCore(broker, link.Send, "1.0.0", "test");

            using (var server = new NamedPipeServerStream(PipeLink.PipeName, PipeDirection.InOut, 1, PipeTransmissionMode.Byte, PipeOptions.Asynchronous))
            {
                link.Start();
                await server.WaitForConnectionAsync().WaitAsync(TimeSpan.FromSeconds(10));
                var reader = new StreamReader(server, new UTF8Encoding(false));
                var writer = new StreamWriter(server, new UTF8Encoding(false)) { NewLine = "\n", AutoFlush = true };

                Assert.Equal("hello", ((Dictionary<string, object>)MiniJson.Parse(reader.ReadLine()))["event"]);
                Assert.Equal("state", ((Dictionary<string, object>)MiniJson.Parse(reader.ReadLine()))["event"]);

                writer.WriteLine("{\"id\":7,\"cmd\":\"request_metar\",\"args\":{\"station\":\"EDDF\"}}");
                var answer = (Dictionary<string, object>)MiniJson.Parse(reader.ReadLine());
                Assert.Equal(7.0, Convert.ToDouble(answer["id"]));
                Assert.Equal(true, answer["ok"]);
                Assert.Equal("metar|EDDF", broker.Calls.Single());

                broker.RaiseMetar("EDDF 081250Z CAVOK");
                Assert.Equal("metar", ((Dictionary<string, object>)MiniJson.Parse(reader.ReadLine()))["event"]);
            }

            // Server weg → das Plugin verbindet sich neu, sobald AeroACARS wieder da ist.
            using (var server2 = new NamedPipeServerStream(PipeLink.PipeName, PipeDirection.InOut, 1, PipeTransmissionMode.Byte, PipeOptions.Asynchronous))
            {
                await server2.WaitForConnectionAsync().WaitAsync(TimeSpan.FromSeconds(15));
                var reader2 = new StreamReader(server2, new UTF8Encoding(false));
                Assert.Equal("hello", ((Dictionary<string, object>)MiniJson.Parse(reader2.ReadLine()))["event"]);
            }
            link.Dispose();
        }

        /// <summary>F10: vPilot wird geschlossen (SessionEnded). Die letzte Meldung
        /// geht noch raus, und das Beenden hängt nicht an der blockierten ReadLine.</summary>
        [Fact]
        public async System.Threading.Tasks.Task Session_ended_is_sent_and_dispose_does_not_hang()
        {
            var broker = new FakeBroker();
            BridgeCore core = null;
            var link = new PipeLink(l => core.HandleLine(l), () => core.SendHelloAndState(), _ => { });
            core = new BridgeCore(broker, link.Send, "1.0.0", "test");
            // Reihenfolge wie im Plugin: erst BridgeCore (meldet), dann Dispose.
            broker.SessionEnded += (s, e) => link.Dispose();

            using (var server = new NamedPipeServerStream(PipeLink.PipeName, PipeDirection.InOut, 1, PipeTransmissionMode.Byte, PipeOptions.Asynchronous))
            {
                link.Start();
                await server.WaitForConnectionAsync().WaitAsync(TimeSpan.FromSeconds(10));
                var reader = new StreamReader(server, new UTF8Encoding(false));
                reader.ReadLine(); // hello
                reader.ReadLine(); // state

                var uhr = System.Diagnostics.Stopwatch.StartNew();
                broker.RaiseSessionEnded();
                uhr.Stop();
                Assert.True(uhr.ElapsedMilliseconds < 1500, "Dispose hing " + uhr.ElapsedMilliseconds + " ms");

                var zeilen = new List<string>();
                string z;
                while ((z = reader.ReadLine()) != null) zeilen.Add(z);
                Assert.Contains(zeilen, l => (string)((Dictionary<string, object>)MiniJson.Parse(l))["event"] == "session_ended");
            }
        }

        /// <summary>F10: Beenden ohne AeroACARS (Plugin wartet auf die Pipe) kehrt sofort zurück.</summary>
        [Fact]
        public void Dispose_without_connection_returns_at_once()
        {
            var link = new PipeLink(_ => null, () => { }, _ => { });
            link.Start();
            var uhr = System.Diagnostics.Stopwatch.StartNew();
            link.Dispose();
            link.Dispose(); // zweimal ist harmlos
            Assert.True(uhr.ElapsedMilliseconds < 1500, "Dispose hing " + uhr.ElapsedMilliseconds + " ms");
        }
    }
}
