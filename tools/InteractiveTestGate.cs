using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Windows.Forms;

namespace FastShot.Testing
{
    internal sealed class RunWindow : Form
    {
        readonly InteractiveTestSession session;
        readonly Label heading, status, detail, shortcut;
        readonly Button stop, restart;
        readonly System.Windows.Forms.Timer timer = new System.Windows.Forms.Timer();
        int hotkey;
        [DllImport("user32.dll", SetLastError = true)] static extern bool RegisterHotKey(IntPtr window, int id, uint modifiers, uint key);
        [DllImport("user32.dll")] static extern bool UnregisterHotKey(IntPtr window, int id);
        [DllImport("user32.dll", SetLastError = true)] static extern bool SetWindowDisplayAffinity(IntPtr window, uint affinity);
        [DllImport("user32.dll", SetLastError = true)] static extern bool GetWindowDisplayAffinity(IntPtr window, out uint affinity);
        [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int w, int h, uint flags);
        [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)] static extern bool SetPropW(IntPtr window, string name, IntPtr value);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr RemovePropW(IntPtr window, string name);
        protected override bool ShowWithoutActivation { get { return true; } }
        public RunWindow(InteractiveTestSession owner)
        {
            session = owner;
            Text = "FastShot — интерактивные тесты";
            AutoScaleDimensions = new SizeF(96, 96); AutoScaleMode = AutoScaleMode.Dpi;
            ClientSize = new Size(430, 262); Font = new Font("Segoe UI", 9);
            FormBorderStyle = FormBorderStyle.FixedDialog; MaximizeBox = false; MinimizeBox = false;
            ShowInTaskbar = false; TopMost = true; StartPosition = FormStartPosition.Manual;
            heading = new Label { Location = new Point(14, 12), Size = new Size(400, 44), Font = new Font("Segoe UI", 11, FontStyle.Bold), AutoEllipsis = true };
            status = new Label { Location = new Point(14, 61), Size = new Size(400, 42), Font = new Font("Segoe UI", 20, FontStyle.Bold) };
            detail = new Label { Location = new Point(14, 108), Size = new Size(400, 55), AutoEllipsis = true };
            shortcut = new Label { Location = new Point(14, 167), Size = new Size(400, 40) };
            stop = new Button { Text = "Стоп", Location = new Point(14, 216), Size = new Size(115, 32) };
            restart = new Button { Text = "Рестарт", Location = new Point(141, 216), Size = new Size(115, 32) };
            var close = new Button { Text = "Закрыть тесты", Location = new Point(268, 216), Size = new Size(146, 32) };
            Controls.AddRange(new Control[] { heading, status, detail, shortcut, stop, restart, close });
            stop.Click += delegate { session.RequestStop(); };
            restart.Click += delegate { session.RequestRestart(); };
            close.Click += delegate { Close(); };
            FormClosing += delegate { timer.Stop(); session.RequestClose(); };
            timer.Interval = 50;
            timer.Tick += delegate
            {
                session.Poll();
                var view = session.Snapshot();
                heading.Text = view.Name;
                status.Text = view.Status;
                detail.Text = view.Detail;
                stop.Enabled = view.CanStop;
                restart.Enabled = view.CanRestart;
                // An overlay may have become topmost since our previous tick.
                SetWindowPos(Handle, new IntPtr(-1), 0, 0, 0, 0, 0x13);
            };
        }
        protected override void OnShown(EventArgs e)
        {
            base.OnShown(e);
            if (!SetPropW(Handle, "FastShot.InteractiveTestController", new IntPtr(1)))
                throw new InvalidOperationException("Не удалось отметить видимый контроллер тестов.");
            var area = Screen.PrimaryScreen.WorkingArea;
            Location = new Point(area.Left + 8, area.Bottom - Height - 8);
            uint affinity;
            if (!SetWindowDisplayAffinity(Handle, 0x11) || !GetWindowDisplayAffinity(Handle, out affinity) || affinity != 0x11)
                throw new InvalidOperationException("Windows не позволяет исключить окно тестов из захвата.");
            hotkey = RegisterHotKey(Handle, 1, 0x4003, 0x13) ? 1 : RegisterHotKey(Handle, 2, 0x4006, 0x79) ? 2 : 0;
            if (hotkey == 0) throw new InvalidOperationException("Не удалось зарезервировать клавишу остановки тестов.");
            shortcut.Text = "Стоп: " + (hotkey == 1 ? "Ctrl + Alt + Pause" : "Ctrl + Shift + F10") + "\nВнешний ввод прерывает текущую попытку.";
            session.WindowReady(Handle, hotkey == 1 ? "Ctrl+Alt+Pause" : "Ctrl+Shift+F10");
            timer.Start();
        }
        protected override void WndProc(ref Message message)
        {
            if (message.Msg == 0x312) { session.RequestStop(); return; }
            base.WndProc(ref message);
        }
        protected override void Dispose(bool disposing)
        {
            if (disposing) { timer.Dispose(); if (hotkey != 0) UnregisterHotKey(Handle, hotkey); if (IsHandleCreated) RemovePropW(Handle, "FastShot.InteractiveTestController"); }
            base.Dispose(disposing);
        }
    }

    public sealed class InteractiveTestSession : IDisposable
    {
        readonly Mutex mutex;
        readonly object sync = new object(), inputLock = new object();
        readonly TestRunState state = new TestRunState();
        readonly InjectedInputState injected = new InjectedInputState();
        readonly List<CaseResult> results = new List<CaseResult>();
        readonly List<Process> processes = new List<Process>();
        readonly List<IntPtr> jobs = new List<IntPtr>();
        readonly ManualResetEvent ready = new ManualResetEvent(false);
        readonly AutoResetEvent changed = new AutoResetEvent(false);
        readonly InteractiveInputMonitor monitor;
        readonly Thread uiThread;
        Exception windowError;
        IntPtr window;
        bool disposed, scenario, workerBusy, waiting, cleanupQueued;
        long baseline, ignoredBaseline;
        int attempt;
        string name, description, reason;
        CaseResult current;
        public string ReportPath { get; set; }
        public string StopShortcut { get; private set; }
        public long LastCountdownMilliseconds { get { return TestRunState.StartDelay; } }
        public bool IsActive { get { lock (sync) return scenario && state.Phase == RunPhase.Running; } }
        public bool IsClosed { get { lock (sync) return disposed || state.Phase == RunPhase.Closed; } }
        public bool WasInterrupted { get { lock (sync) return monitor.Activity.Version != baseline; } }
        public IntPtr ControlWindow { get { return window; } }
        public CaseResult[] Results { get { lock (sync) return results.ToArray(); } }
        static long Now { get { return (long)(Stopwatch.GetTimestamp() * 1000.0 / Stopwatch.Frequency); } }

        public sealed class CaseResult
        {
            public string Name { get; set; }
            public int Attempt { get; set; }
            public string Status { get; set; }
            public string Reason { get; set; }
            public string InputPacket { get; set; }
            public int IgnoredTestPackets { get; set; }
            public long ElapsedMilliseconds { get; set; }
        }
        public sealed class View
        {
            public string Name, Status, Detail;
            public bool CanStop, CanRestart;
        }
        public static string FailureStatus(Exception error)
        {
            return error is TestInterferenceException ? "interrupted" : error is TestEnvironmentException ? "invalid" : error is OperationCanceledException ? "cancelled" : "failed";
        }
        public InteractiveTestSession()
        {
            if (!Environment.UserInteractive) throw new InvalidOperationException("Для теста нужен рабочий стол Windows.");
            mutex = new Mutex(false, @"Local\FastShot.InteractiveTests");
            bool acquired;
            try { acquired = mutex.WaitOne(0); } catch (AbandonedMutexException) { acquired = true; }
            if (!acquired) { mutex.Dispose(); throw new InvalidOperationException("Другой интерактивный тест уже запущен."); }
            try
            {
                monitor = new InteractiveInputMonitor();
                uiThread = new Thread(delegate()
                {
                    try
                    {
                        SetThreadDpiAwarenessContext(new IntPtr(-4));
                        Application.SetUnhandledExceptionMode(UnhandledExceptionMode.ThrowException);
                        Application.EnableVisualStyles();
                        using (var form = new RunWindow(this)) Application.Run(form);
                    }
                    catch (Exception error) { windowError = error; RequestClose(); ready.Set(); }
                });
                uiThread.IsBackground = true; uiThread.SetApartmentState(ApartmentState.STA); uiThread.Start();
                if (!ready.WaitOne(5000)) throw new InvalidOperationException("Окно управления тестом не открылось.");
                if (windowError != null) throw windowError;
            }
            catch { if (monitor != null) monitor.Dispose(); mutex.ReleaseMutex(); mutex.Dispose(); throw; }
        }
        internal void WindowReady(IntPtr handle, string shortcut)
        {
            window = handle; StopShortcut = shortcut; ready.Set();
        }
        public void BeginScenario(string scenarioName, string scenarioDescription)
        {
            lock (sync)
            {
                if (IsClosed) throw new OperationCanceledException("Тесты закрыты.");
                if (workerBusy) throw new InvalidOperationException("Предыдущий сценарий не завершён.");
                name = scenarioName; description = scenarioDescription; reason = null; attempt = 0;
                scenario = true; waiting = false; state.Prepare(Now);
            }
        }
        public void WaitForAttempt()
        {
            lock (sync) waiting = true;
            while (true)
            {
                lock (sync)
                {
                    if (IsClosed) throw new OperationCanceledException("Тесты закрыты пользователем.");
                    if (state.Phase == RunPhase.Running) { waiting = false; return; }
                }
                changed.WaitOne(100);
            }
        }
        // Compatibility for one-off helpers; maintained suites use Invoke-InteractiveScenario.
        public void WaitForStart(string scenarioName, string scenarioDescription)
        {
            if (IsActive) CompleteCase();
            BeginScenario(scenarioName, scenarioDescription); WaitForAttempt();
        }
        internal void Poll()
        {
            bool clean = false;
            lock (sync)
            {
                if (!scenario || IsClosed) return;
                try
                {
                    monitor.CheckHealth();
                    if (state.Phase == RunPhase.Running) monitor.CheckSince(baseline);
                    var previous = state.Phase;
                    state.Tick(Now, monitor.Activity.LastActivity, state.Phase != RunPhase.Running && monitor.HasHeldInput, waiting && !workerBusy && !cleanupQueued);
                    if (previous != RunPhase.Running && state.Phase == RunPhase.Running)
                    {
                        baseline = monitor.Activity.Version;
                        ignoredBaseline = monitor.Activity.IgnoredTestPackets;
                        workerBusy = true; reason = null;
                        current = new CaseResult { Name = name, Attempt = ++attempt, Status = "running" };
                        results.Add(current); changed.Set();
                    }
                    if (previous != state.Phase) changed.Set();
                }
                catch (Exception error)
                {
                    reason = error.Message;
                    state.Stop(Now, error is TestInterferenceException ? StopKind.ExternalInput : StopKind.Environment);
                    clean = true;
                }
            }
            if (clean) InterruptCleanup();
        }
        public void RequireActive()
        {
            lock (sync)
            {
                if (IsClosed) throw new OperationCanceledException("Тесты закрыты пользователем.");
                if (!scenario || state.Phase != RunPhase.Running) throw StopException();
                monitor.CheckSince(baseline);
            }
        }
        Exception StopException()
        {
            if (state.StopReason == StopKind.ExternalInput) return new TestInterferenceException(monitor.Activity.LatestReason);
            if (state.StopReason == StopKind.Environment) return new TestEnvironmentException(reason ?? "Контроль ввода недоступен.", null);
            return new OperationCanceledException("Сценарий остановлен; рестарт запустит его с начала.");
        }
        public Exception ClassifyFailure(Exception error)
        {
            lock (sync)
            {
                if (state.Phase == RunPhase.Stopping || IsClosed) error = StopException();
                else try { monitor.CheckSince(baseline); } catch (Exception observed) { error = observed; }
                reason = error.Message;
                if (!IsClosed) state.Stop(Now, error is TestInterferenceException ? StopKind.ExternalInput : error is TestEnvironmentException ? StopKind.Environment : error is OperationCanceledException ? StopKind.Manual : StopKind.Failure);
                Record(FailureStatus(error), error.Message);
            }
            ReleaseOwnedInput();
            return error;
        }
        void Record(string status, string message)
        {
            if (current == null || current.Status != "running") return;
            current.Status = status; current.Reason = message;
            current.ElapsedMilliseconds = state.Elapsed(Now);
            current.InputPacket = monitor.LastPacket;
            current.IgnoredTestPackets = (int)(monitor.Activity.IgnoredTestPackets - ignoredBaseline);
        }
        public void ReadyForRetry()
        {
            CleanupAttemptProcesses(); HideFixtures(); ReleaseOwnedInput();
            lock (sync) { workerBusy = false; waiting = false; state.ReadyForRetry(Now); changed.Set(); }
        }
        public void CompleteCase()
        {
            RequireActive();
            if (injected.IsHeld) throw new TestEnvironmentException("Сценарий оставил нажатые клавиши или кнопки.", null);
            CleanupAttemptProcesses();
            lock (sync)
            {
                RequireActive(); state.Pass(Now); Record("passed", null); workerBusy = false;
            }
            while (true)
            {
                lock (sync)
                {
                    if (IsClosed) return; // The completed verdict is preserved.
                    if (state.Phase == RunPhase.Finished) { scenario = false; return; }
                }
                changed.WaitOne(100);
            }
        }
        public void RequestStop()
        {
            lock (sync) { if (!scenario || IsClosed || state.Phase == RunPhase.FinishedNotice || state.Phase == RunPhase.Finished) return; state.Stop(Now, StopKind.Manual); reason = "Остановлено. Рестарт начнёт сценарий заново."; changed.Set(); }
            InterruptCleanup();
        }
        public void RequestRestart()
        {
            lock (sync) { if (!scenario || IsClosed || state.Phase == RunPhase.FinishedNotice || state.Phase == RunPhase.Finished) return; state.Restart(Now, workerBusy); reason = null; changed.Set(); }
            if (workerBusy) InterruptCleanup();
        }
        public void RequestClose()
        {
            lock (sync) { state.Close(Now); changed.Set(); }
            if (monitor != null) InterruptCleanup();
        }
        public View Snapshot()
        {
            lock (sync)
            {
                var view = new View { Name = name ?? "Подготовка теста", CanStop = scenario, CanRestart = scenario };
                string time = TimeSpan.FromMilliseconds(state.Elapsed(Now)).ToString(@"mm\:ss\.ff");
                switch (state.Phase)
                {
                    case RunPhase.Countdown: view.Status = "Автостарт через " + state.RemainingSeconds(Now) + " с"; view.Detail = description + "\nВнешний ввод отложит запуск."; break;
                    case RunPhase.Running: view.Status = time; view.Detail = "Тест выполняется. Для остановки используйте кнопку или горячую клавишу."; break;
                    case RunPhase.RetryWait: view.Status = "Повтор через " + state.RemainingSeconds(Now) + " с"; view.Detail = time + " · " + reason + "\nОжидание 30 секунд бездействия."; break;
                    case RunPhase.Stopping: view.Status = "Остановка · " + time; view.Detail = reason; break;
                    case RunPhase.Stopped: view.Status = "Остановлено · " + time; view.Detail = reason ?? "Нажмите «Рестарт», чтобы начать заново."; break;
                    case RunPhase.FinishedNotice: case RunPhase.Finished: view.Status = "Тест окончен · " + time; view.Detail = "Проверка пройдена."; view.CanRestart = view.CanStop = false; break;
                    default: view.Status = "Тесты закрыты"; break;
                }
                return view;
            }
        }

        sealed class InputLease : IDisposable
        {
            object gate;
            public InputLease(object gate) { this.gate = gate; }
            public void Dispose() { if (gate != null) { Monitor.Exit(gate); gate = null; } }
        }
        public IDisposable EnterInput(bool releaseOnly)
        {
            Monitor.Enter(inputLock);
            try { if (!releaseOnly) RequireActive(); return new InputLease(inputLock); }
            catch { Monitor.Exit(inputLock); throw; }
        }
        [DllImport("user32.dll", EntryPoint = "keybd_event")] static extern void ReleaseKey(byte key, byte scan, uint flags, UIntPtr extra);
        [DllImport("user32.dll", EntryPoint = "mouse_event")] static extern void ReleaseMouse(uint flags, uint x, uint y, uint data, UIntPtr extra);
        public void TrackKey(int key, bool pressed) { injected.Key(key, pressed); }
        public void TrackMouse(uint flags) { injected.Mouse(flags); }
        public bool AllowKeyRelease(int key) { return injected.AllowKeyRelease(key, monitor.Activity); }
        public uint FilterMouseRelease(uint flags) { return injected.FilterMouseRelease(flags, monitor.Activity); }
        void ReleaseOwnedInput()
        {
            lock (inputLock)
            {
                foreach (int key in injected.HeldKeys) { if (AllowKeyRelease(key)) ReleaseKey((byte)key, 0, 2, new UIntPtr(InputActivity.TestInputMarker)); injected.Key(key, false); }
                uint flags = FilterMouseRelease(4 | 16 | 64);
                if (flags != 0) ReleaseMouse(flags, 0, 0, 0, new UIntPtr(InputActivity.TestInputMarker));
                injected.Mouse(4 | 16 | 64);
            }
        }
        public void RegisterProcess(Process process)
        {
            lock (sync)
            {
                RequireActive();
                var handle = process.Handle;
                foreach (var existing in jobs)
                {
                    bool member;
                    if (!IsProcessInJob(handle, existing, out member)) throw new TestEnvironmentException("Не удалось проверить принадлежность тестового процесса.", null);
                    if (member) { processes.Add(process); return; }
                }
                var job = CreateJobObjectW(IntPtr.Zero, null);
                if (job == IntPtr.Zero) throw new TestEnvironmentException("Не удалось создать группу тестовых процессов.", null);
                var limits = new JobLimits(); limits.Basic.Flags = 0x2000; // KILL_ON_JOB_CLOSE, including children.
                if (!SetInformationJobObject(job, 9, ref limits, (uint)Marshal.SizeOf(typeof(JobLimits))) || !AssignProcessToJobObject(job, handle))
                {
                    CloseHandle(job);
                    throw new TestEnvironmentException("Не удалось изолировать завершение тестовых процессов.", null);
                }
                jobs.Add(job); processes.Add(process);
            }
        }
        public void CleanupAttemptProcesses()
        {
            IntPtr[] ownedJobs;
            lock (sync) { ownedJobs = jobs.ToArray(); jobs.Clear(); processes.Clear(); }
            foreach (var job in ownedJobs) CloseHandle(job);
        }
        [StructLayout(LayoutKind.Sequential)] struct BasicJobLimits { public long ProcessTime, JobTime; public uint Flags; public UIntPtr MinWorkingSet, MaxWorkingSet; public uint ActiveProcesses; public UIntPtr Affinity; public uint Priority, Scheduling; }
        [StructLayout(LayoutKind.Sequential)] struct IoCounters { public ulong ReadOperations, WriteOperations, OtherOperations, ReadBytes, WriteBytes, OtherBytes; }
        [StructLayout(LayoutKind.Sequential)] struct JobLimits { public BasicJobLimits Basic; public IoCounters Io; public UIntPtr ProcessMemory, JobMemory, PeakProcessMemory, PeakJobMemory; }
        [DllImport("kernel32.dll", CharSet = CharSet.Unicode)] static extern IntPtr CreateJobObjectW(IntPtr attributes, string name);
        [DllImport("kernel32.dll")] static extern bool SetInformationJobObject(IntPtr job, int infoClass, ref JobLimits info, uint size);
        [DllImport("kernel32.dll")] static extern bool AssignProcessToJobObject(IntPtr job, IntPtr process);
        [DllImport("kernel32.dll")] static extern bool IsProcessInJob(IntPtr process, IntPtr job, out bool member);
        [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);
        void InterruptCleanup()
        {
            ReleaseOwnedInput();
            lock (sync) { if (cleanupQueued) return; cleanupQueued = true; }
            ThreadPool.QueueUserWorkItem(delegate { try { CleanupAttemptProcesses(); HideFixtures(); } finally { lock (sync) cleanupQueued = false; } });
        }
        delegate bool EnumCallback(IntPtr handle, IntPtr data);
        [DllImport("user32.dll")] static extern bool EnumWindows(EnumCallback callback, IntPtr data);
        [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr handle, out uint process);
        [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr handle, int command);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowTextW(IntPtr handle, StringBuilder text, int count);
        [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClassNameW(IntPtr handle, StringBuilder text, int count);
        [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
        [DllImport("user32.dll")] static extern bool PostMessageW(IntPtr handle, uint msg, IntPtr wparam, IntPtr lparam);
        void HideFixtures()
        {
            uint own = (uint)Process.GetCurrentProcess().Id;
            EnumWindows(delegate(IntPtr handle, IntPtr data)
            {
                uint pid; GetWindowThreadProcessId(handle, out pid);
                if (pid == own && handle != window)
                {
                    var title = new StringBuilder(256); var kind = new StringBuilder(128);
                    GetWindowTextW(handle, title, title.Capacity); GetClassNameW(handle, kind, kind.Capacity);
                    if (title.ToString().StartsWith("FastShot", StringComparison.Ordinal) && kind.ToString().StartsWith("WindowsForms10.", StringComparison.Ordinal)) ShowWindow(handle, 0);
                }
                return true;
            }, IntPtr.Zero);
        }
        public void Dispose()
        {
            if (disposed) return;
            RequestClose(); CleanupAttemptProcesses(); ReleaseOwnedInput();
            lock (sync) { Record("cancelled", "Сценарий не завершён."); disposed = true; }
            if (window != IntPtr.Zero) PostMessageW(window, 0x10, IntPtr.Zero, IntPtr.Zero);
            uiThread.Join(3000); monitor.Dispose(); mutex.ReleaseMutex(); mutex.Dispose();
            ready.Dispose(); changed.Dispose();
        }
    }
}
