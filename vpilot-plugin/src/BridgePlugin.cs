using System;
using System.Diagnostics;
using System.IO;
using System.Reflection;
using RossCarlson.Vatsim.Vpilot.Plugins;

namespace AeroAcars.VpilotBridge
{
    /// <summary>
    /// Einstieg für vPilot. vPilot lädt jede DLL im Ordner Plugins, sucht
    /// IPlugin-Klassen und ruft Initialize auf. Alles Weitere steckt in
    /// BridgeCore (Übersetzung) und PipeLink (Verbindung zu AeroACARS).
    /// </summary>
    public sealed class BridgePlugin : IPlugin
    {
        public string Name => "AeroACARS-Brücke";

        private IBroker _broker;
        private PipeLink _link;
        private string _logPath;

        public void Initialize(IBroker broker)
        {
            _broker = broker;
            _logPath = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
                "AeroACARS", "vpilot-bruecke.log");

            string pluginVersion = Assembly.GetExecutingAssembly().GetName().Version?.ToString(3) ?? "";
            string vpilotVersion = "";
            string vpilotPath = "";
            try
            {
                vpilotPath = Process.GetCurrentProcess().MainModule.FileName ?? "";
                vpilotVersion = FileVersionInfo.GetVersionInfo(vpilotPath).FileVersion ?? "";
            }
            catch { /* nur zur Anzeige und zum späteren Start */ }

            BridgeCore core = null;
            _link = new PipeLink(
                line => core.HandleLine(line),
                () => core.SendHelloAndState(),
                Log);
            core = new BridgeCore(broker, _link.Send, pluginVersion, vpilotVersion, vpilotPath);
            broker.SessionEnded += (s, e) => _link.Dispose();
            _link.Start();
            Log("gestartet, Plugin " + pluginVersion + ", vPilot " + vpilotVersion);
        }

        private void Log(string message)
        {
            try { _broker?.PostDebugMessage("AeroACARS: " + message); } catch { }
            try
            {
                Directory.CreateDirectory(Path.GetDirectoryName(_logPath));
                var fi = new FileInfo(_logPath);
                if (fi.Exists && fi.Length > 1_000_000) fi.Delete();
                File.AppendAllText(_logPath, DateTime.UtcNow.ToString("u") + " " + message + Environment.NewLine);
            }
            catch { }
        }
    }
}
