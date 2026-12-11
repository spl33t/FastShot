namespace FastShot.Testing
{
    using System;
    using System.ComponentModel;
    using System.Collections.Generic;
    using System.Diagnostics;
    using System.Runtime.InteropServices;
    using System.Threading;
    using System.Windows.Forms;

    public sealed class TestInterferenceException : OperationCanceledException
    {
        public TestInterferenceException(string reason) : base("Прогон прерван: посторонний ввод (" + reason + "). Результат не является ошибкой FastShot.") { }
    }

    public sealed class TestEnvironmentException : InvalidOperationException
    {
        public TestEnvironmentException(string message, Exception inner) : base(message, inner) { }
    }

    public sealed class InputActivity
    {
        public const uint TestInputMarker = 0x46535431;
        private string reason;
        private int ignored;
        private int physicalButtons;
        private readonly HashSet<int> physicalKeys = new HashSet<int>();
        private long version, lastActivity;
        private string latestReason;
        public string Reason { get { return Volatile.Read(ref reason); } }
        public int IgnoredTestPackets { get { return Volatile.Read(ref ignored); } }
        public int PhysicalButtons { get { return Volatile.Read(ref physicalButtons); } }
        public long Version { get { return Interlocked.Read(ref version); } }
        public long LastActivity { get { return Interlocked.Read(ref lastActivity); } }
        public string LatestReason { get { return Volatile.Read(ref latestReason); } }
        public int[] PhysicalKeys { get { lock (physicalKeys) { var value = new int[physicalKeys.Count]; physicalKeys.CopyTo(value); return value; } } }
        private void Record(string source)
        {
            Volatile.Write(ref latestReason, source);
            Interlocked.Exchange(ref lastActivity, (long)(Stopwatch.GetTimestamp() * 1000.0 / Stopwatch.Frequency));
            Interlocked.Increment(ref version);
            Interlocked.CompareExchange(ref reason, source, null);
        }
        public bool IsPhysicalKeyDown(int key) { lock (physicalKeys) return physicalKeys.Contains(key); }
        public bool IsTestInput(uint extra)
        {
            if (extra != TestInputMarker) return false;
            Interlocked.Increment(ref ignored);
            return true;
        }
        public void Mouse(int dx, int dy, ushort buttons, bool absolute)
        {
            if ((buttons & 1) != 0) physicalButtons |= 1;
            if ((buttons & 2) != 0) physicalButtons &= ~1;
            if ((buttons & 4) != 0) physicalButtons |= 2;
            if ((buttons & 8) != 0) physicalButtons &= ~2;
            if ((buttons & 16) != 0) physicalButtons |= 4;
            if ((buttons & 32) != 0) physicalButtons &= ~4;
            if (dx != 0 || dy != 0 || buttons != 0 || absolute) Record("мышь или тачпад");
        }
        public void Keyboard(ushort key) { Keyboard(key, false); }
        public void Keyboard(ushort key, bool released)
        {
            if (key == 255) return;
            lock (physicalKeys) { if (released || key == 19 || key == 44) physicalKeys.Remove(key); else physicalKeys.Add(key); }
            Record("клавиатура");
        }
    }

    public sealed class InjectedInputState
    {
        private readonly object sync = new object();
        private readonly HashSet<int> keys = new HashSet<int>();
        private int buttons;
        public bool IsHeld { get { lock (sync) return keys.Count != 0 || buttons != 0; } }
        public void Key(int key, bool pressed) { lock (sync) { if (pressed) keys.Add(key); else keys.Remove(key); } }
        public void Mouse(uint flags)
        {
            lock (sync)
            {
                if ((flags & 2) != 0) buttons |= 1;
                if ((flags & 4) != 0) buttons &= ~1;
                if ((flags & 8) != 0) buttons |= 2;
                if ((flags & 16) != 0) buttons &= ~2;
                if ((flags & 32) != 0) buttons |= 4;
                if ((flags & 64) != 0) buttons &= ~4;
            }
        }
        public bool AllowKeyRelease(int key, InputActivity physical)
        {
            lock (sync) return keys.Contains(key) && (physical == null || !physical.IsPhysicalKeyDown(key));
        }
        public uint FilterMouseRelease(uint flags, InputActivity physical)
        {
            lock (sync)
            {
                int owned = buttons & ~(physical == null ? 0 : physical.PhysicalButtons);
                return flags & (uint)(((owned & 1) != 0 ? 4 : 0) | ((owned & 2) != 0 ? 16 : 0) | ((owned & 4) != 0 ? 64 : 0));
            }
        }
        public int[] HeldKeys { get { lock (sync) { var value = new int[keys.Count]; keys.CopyTo(value); return value; } } }
    }

    // RAWINPUT is delivered from devices, separately from injected legacy input.
    // INPUTSINK observes physical input without consuming or blocking it.
    internal sealed class InteractiveInputMonitor : IDisposable
    {
        [StructLayout(LayoutKind.Sequential)]
        private struct Device { public ushort Page, Usage; public uint Flags; public IntPtr Target; }
        [StructLayout(LayoutKind.Sequential)]
        private struct Header { public uint Type, Size; public IntPtr Device; public UIntPtr WParam; }
        [DllImport("user32.dll", SetLastError = true)] private static extern bool RegisterRawInputDevices(Device[] devices, uint count, uint size);
        [DllImport("user32.dll", SetLastError = true)] private static extern uint GetRawInputData(IntPtr input, uint command, IntPtr data, ref uint size, uint headerSize);
        [DllImport("user32.dll")] private static extern bool PostMessageW(IntPtr window, uint message, IntPtr wParam, IntPtr lParam);
        [DllImport("user32.dll")] private static extern short GetAsyncKeyState(int key);
        private readonly ManualResetEvent ready = new ManualResetEvent(false);
        private readonly Thread thread;
        private IntPtr handle;
        private Exception failure;
        private bool disposed;
        public readonly InputActivity Activity = new InputActivity();
        public string LastPacket { get; private set; }

        private static Device[] Devices(IntPtr target, uint flags)
        {
            return new[] { new Device { Page = 1, Usage = 2, Flags = flags, Target = target }, new Device { Page = 1, Usage = 6, Flags = flags, Target = target } };
        }

        private sealed class Sink : NativeWindow
        {
            private readonly InteractiveInputMonitor owner;
            public Sink(InteractiveInputMonitor owner) { this.owner = owner; }
            protected override void WndProc(ref Message message)
            {
                if (message.Msg == 0x00ff)
                {
                    try { owner.Read(message.LParam); }
                    catch (Exception error) { Interlocked.CompareExchange(ref owner.failure, error, null); }
                }
                if (message.Msg == 0x0010) { Application.ExitThread(); return; }
                base.WndProc(ref message);
            }
        }

        public InteractiveInputMonitor()
        {
            thread = new Thread(delegate()
            {
                var sink = new Sink(this);
                bool registered = false;
                try
                {
                    sink.CreateHandle(new CreateParams { Caption = "FastShot test input observer", Parent = new IntPtr(-3) });
                    handle = sink.Handle;
                    registered = RegisterRawInputDevices(Devices(handle, 0x100), 2, (uint)Marshal.SizeOf(typeof(Device)));
                    if (!registered) throw new Win32Exception(Marshal.GetLastWin32Error());
                    ready.Set();
                    Application.Run();
                }
                catch (Exception error) { Interlocked.CompareExchange(ref failure, error, null); ready.Set(); }
                finally
                {
                    if (registered) RegisterRawInputDevices(Devices(IntPtr.Zero, 1), 2, (uint)Marshal.SizeOf(typeof(Device)));
                    sink.DestroyHandle();
                }
            });
            thread.IsBackground = true;
            thread.SetApartmentState(ApartmentState.STA);
            thread.Start();
            if (!ready.WaitOne(3000)) { Dispose(); throw new TestEnvironmentException("Не удалось запустить контроль постороннего ввода.", null); }
            for (int key = 1; key < 255; key++)
                if ((GetAsyncKeyState(key) & 0x8000) != 0) Activity.Keyboard((ushort)key);
            try { CheckHealth(); } catch { Dispose(); throw; }
        }

        private void Read(IntPtr input)
        {
            uint size = 0;
            uint headerSize = (uint)Marshal.SizeOf(typeof(Header));
            if (GetRawInputData(input, 0x10000003, IntPtr.Zero, ref size, headerSize) == uint.MaxValue) throw new Win32Exception(Marshal.GetLastWin32Error());
            if (size < headerSize || size > 1048576) throw new InvalidOperationException("Некорректный пакет RAWINPUT.");
            IntPtr data = Marshal.AllocHGlobal((int)size);
            try
            {
                if (GetRawInputData(input, 0x10000003, data, ref size, headerSize) != size) throw new Win32Exception(Marshal.GetLastWin32Error());
                uint kind = (uint)Marshal.ReadInt32(data);
                IntPtr body = IntPtr.Add(data, (int)headerSize);
                var header = (Header)Marshal.PtrToStructure(data, typeof(Header));
                // Device can be zero for a precision touchpad. Do not filter it out.
                if (kind == 0 && size >= headerSize + 24)
                {
                    uint extra = (uint)Marshal.ReadInt32(body, 20);
                    LastPacket = "mouse; extra=" + extra.ToString("X") + "; deviceZero=" + (header.Device == IntPtr.Zero);
                    if (Activity.IsTestInput(extra)) return;
                    Activity.Mouse(Marshal.ReadInt32(body, 12), Marshal.ReadInt32(body, 16), (ushort)Marshal.ReadInt16(body, 4), (Marshal.ReadInt16(body) & 1) != 0);
                }
                else if (kind == 1 && size >= headerSize + 16)
                {
                    uint extra = (uint)Marshal.ReadInt32(body, 12);
                    LastPacket = "keyboard; extra=" + extra.ToString("X") + "; deviceZero=" + (header.Device == IntPtr.Zero);
                    if (Activity.IsTestInput(extra)) return;
                    Activity.Keyboard((ushort)Marshal.ReadInt16(body, 6), (Marshal.ReadInt16(body, 2) & 1) != 0);
                }
            }
            finally { Marshal.FreeHGlobal(data); }
        }

        public void CheckHealth()
        {
            var error = Volatile.Read(ref failure);
            if (error != null) throw new TestEnvironmentException("Контроль ввода не работает; результат теста недостоверен.", error);
        }

        public void CheckSince(long baseline)
        {
            CheckHealth();
            if (Activity.Version != baseline) throw new TestInterferenceException(Activity.LatestReason);
        }

        public bool HasHeldInput
        {
            get
            {
                foreach (int key in Activity.PhysicalKeys)
                {
                    if ((GetAsyncKeyState(key) & 0x8000) != 0) return true;
                    Activity.Keyboard((ushort)key, true);
                }
                return ((Activity.PhysicalButtons & 1) != 0 && (GetAsyncKeyState(1) & 0x8000) != 0)
                    || ((Activity.PhysicalButtons & 2) != 0 && (GetAsyncKeyState(2) & 0x8000) != 0)
                    || ((Activity.PhysicalButtons & 4) != 0 && (GetAsyncKeyState(4) & 0x8000) != 0);
            }
        }

        public void Check()
        {
            CheckHealth();
            if (Activity.Reason != null) throw new TestInterferenceException(Activity.Reason);
        }

        public void Dispose()
        {
            if (disposed) return;
            disposed = true;
            if (handle != IntPtr.Zero) PostMessageW(handle, 0x10, IntPtr.Zero, IntPtr.Zero);
            if (!thread.Join(3000)) throw new TestEnvironmentException("Поток контроля ввода не завершился.", null);
            ready.Dispose();
        }
    }
}
