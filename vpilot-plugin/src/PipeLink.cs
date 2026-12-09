using System;
using System.Collections.Concurrent;
using System.IO;
using System.IO.Pipes;
using System.Text;
using System.Threading;

namespace AeroAcars.VpilotBridge
{
    /// <summary>
    /// Hält die Verbindung zu AeroACARS. AeroACARS ist der Pipe-Server; das
    /// Plugin verbindet sich und versucht es alle paar Sekunden neu, damit es
    /// egal ist, wer zuerst startet. Ausgehende Zeilen laufen über eine
    /// Warteschlange und einen eigenen Schreib-Thread, damit vPilots
    /// Ereignis-Thread nie an der Pipe hängen bleibt.
    /// </summary>
    public sealed class PipeLink : IDisposable
    {
        public const string PipeName = "AeroACARS.vPilot.v1";
        private const int RetryMs = 3000;
        private const int ConnectTimeoutMs = 1000;
        private const int MaxQueued = 500;
        /// <summary>So lange darf Dispose warten, bis die letzten Zeilen (z. B.
        /// session_ended) geschrieben sind.</summary>
        private const int DrainMs = 500;

        private readonly Func<string, string> _handleLine;
        private readonly Action _onConnected;
        private readonly Action<string> _log;
        private readonly CancellationTokenSource _stop = new CancellationTokenSource();
        private readonly BlockingCollection<string> _outbox = new BlockingCollection<string>(new ConcurrentQueue<string>());
        private volatile bool _connected;
        private volatile bool _writing;
        private Thread _thread;

        public PipeLink(Func<string, string> handleLine, Action onConnected, Action<string> log)
        {
            _handleLine = handleLine;
            _onConnected = onConnected;
            _log = log ?? (_ => { });
        }

        public void Start()
        {
            _thread = new Thread(Run) { IsBackground = true, Name = "AeroACARS vPilot-Brücke" };
            _thread.Start();
        }

        /// <summary>Zeile senden; ohne Verbindung wird sie verworfen (AeroACARS
        /// holt sich beim Verbinden den Stand ohnehin neu).</summary>
        public void Send(string line)
        {
            if (!_connected || _outbox.Count >= MaxQueued) return;
            _outbox.Add(line);
        }

        private void Run()
        {
            while (!_stop.IsCancellationRequested)
            {
                try
                {
                    using (var pipe = new NamedPipeClientStream(".", PipeName, PipeDirection.InOut, PipeOptions.Asynchronous))
                    {
                        pipe.Connect(ConnectTimeoutMs);
                        _log("verbunden mit AeroACARS");
                        Serve(pipe);
                    }
                }
                catch (TimeoutException) { /* AeroACARS läuft nicht: später neu */ }
                catch (IOException ex) { if (!_stop.IsCancellationRequested) _log("Pipe getrennt: " + ex.Message); }
                catch (ObjectDisposedException) { /* Leitung beim Trennen/Beenden geschlossen */ }
                catch (OperationCanceledException) { }
                catch (Exception ex) { _log("Pipe-Fehler: " + ex); }
                finally
                {
                    _connected = false;
                    while (_outbox.TryTake(out _)) { }
                }
                _stop.Token.WaitHandle.WaitOne(RetryMs);
            }
        }

        private void Serve(NamedPipeClientStream pipe)
        {
            var utf8 = new UTF8Encoding(false);
            var reader = new StreamReader(pipe, utf8, false, 4096, leaveOpen: true);
            var writer = new StreamWriter(pipe, utf8, 4096, leaveOpen: true) { NewLine = "\n", AutoFlush = true };
            using (var linkDown = CancellationTokenSource.CreateLinkedTokenSource(_stop.Token))
            // F10: ReadLine lässt sich nicht abbrechen; beim Trennen/Beenden die
            // Leitung schließen, dann kehrt sie sofort zurück, statt zu hängen.
            using (linkDown.Token.Register(() => { try { pipe.Dispose(); } catch (Exception) { } }))
            {
                var writerThread = new Thread(() => WriteLoop(writer, linkDown)) { IsBackground = true, Name = "AeroACARS vPilot-Brücke (Schreiben)" };
                _connected = true;
                writerThread.Start();
                _onConnected();
                try
                {
                    string line;
                    while (!_stop.IsCancellationRequested && (line = reader.ReadLine()) != null)
                    {
                        string answer = _handleLine(line);
                        if (answer != null) Send(answer);
                    }
                }
                finally
                {
                    _connected = false;
                    linkDown.Cancel();
                    writerThread.Join(2000);
                }
            }
        }

        private void WriteLoop(StreamWriter writer, CancellationTokenSource linkDown)
        {
            try
            {
                foreach (var line in _outbox.GetConsumingEnumerable(linkDown.Token))
                {
                    _writing = true;
                    try { writer.WriteLine(line); }
                    finally { _writing = false; }
                }
            }
            catch (OperationCanceledException) { }
            catch (IOException) { }
            catch (ObjectDisposedException) { }
            // F10: Schreiben kaputt → auch das Lesen beenden, damit Run neu verbindet.
            try { linkDown.Cancel(); } catch (ObjectDisposedException) { }
        }

        public void Dispose()
        {
            if (_stop.IsCancellationRequested) return;
            // Letzte Zeilen (session_ended) noch rausschicken, aber nie lange warten.
            var bis = DateTime.UtcNow.AddMilliseconds(DrainMs);
            while (_connected && (_outbox.Count > 0 || _writing) && DateTime.UtcNow < bis)
                Thread.Sleep(5);
            _stop.Cancel();
            _thread?.Join(1000);
        }
    }
}
