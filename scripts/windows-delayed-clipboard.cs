// A single synthetic delayed PNG on an empty, disposable hosted desktop.
// Keep message dispatch independent of the PowerShell UI Automation thread.
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;

public sealed class DelayedClipboard : NativeWindow, IDisposable {
    [DllImport("user32.dll")] static extern bool OpenClipboard(IntPtr window);
    [DllImport("user32.dll")] static extern bool CloseClipboard();
    [DllImport("user32.dll")] static extern int CountClipboardFormats();
    [DllImport("user32.dll")] static extern bool EmptyClipboard();
    [DllImport("user32.dll")] static extern IntPtr GetClipboardOwner();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern uint RegisterClipboardFormat(string name);
    [DllImport("user32.dll")] static extern bool IsClipboardFormatAvailable(uint format);
    [DllImport("user32.dll")] static extern IntPtr SetClipboardData(uint format, IntPtr memory);
    [DllImport("kernel32.dll")] static extern IntPtr GlobalAlloc(uint flags, UIntPtr bytes);
    [DllImport("kernel32.dll")] static extern IntPtr GlobalLock(IntPtr memory);
    [DllImport("kernel32.dll")] static extern bool GlobalUnlock(IntPtr memory);
    [DllImport("kernel32.dll")] static extern IntPtr GlobalFree(IntPtr memory);

    readonly ManualResetEvent ready = new ManualResetEvent(false);
    readonly ManualResetEvent requested = new ManualResetEvent(false);
    readonly ManualResetEvent cancelled = new ManualResetEvent(false);
    readonly ManualResetEvent rendered = new ManualResetEvent(false);
    readonly ManualResetEvent stopping = new ManualResetEvent(false);
    readonly byte[] png;
    readonly Thread thread;
    uint format;
    volatile string failure;
    public int DelayMilliseconds { get; private set; }

    public DelayedClipboard(byte[] data) {
        if (Environment.GetEnvironmentVariable("GITHUB_ACTIONS") != "true" ||
            Environment.GetEnvironmentVariable("RUNNER_ENVIRONMENT") != "github-hosted" ||
            Environment.GetEnvironmentVariable("RUNNER_OS") != "Windows" ||
            data == null || data.Length < 8 || data.Length > 32768)
            throw new InvalidOperationException("Disposable Windows synthetic fixture required.");
        png = data;
        thread = new Thread(Run);
        thread.IsBackground = true;
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        Await(ready, "register delayed PNG");
    }

    void Await(ManualResetEvent signal, string step) {
        if (!signal.WaitOne(10000)) throw new TimeoutException("Timed out waiting to " + step);
        if (failure != null) throw new InvalidOperationException(failure);
    }
    public void CheckIdle() {
        if (requested.WaitOne(0)) throw new InvalidOperationException("Image requested before the test action.");
    }
    public void WaitForRequest() { Await(requested, "observe the pending clipboard request"); }
    public void ConfirmCancelled() {
        if (!requested.WaitOne(0) || rendered.WaitOne(0))
            throw new InvalidOperationException("Expected one outstanding image request.");
        cancelled.Set();
        Await(rendered, "deliver the late reply");
    }

    void Run() {
        try {
            CreateHandle(new CreateParams { Caption = "Consilium synthetic image", Parent = new IntPtr(-3) });
            format = RegisterClipboardFormat("PNG");
            if (format == 0 || !OpenClipboard(Handle)) throw new InvalidOperationException("Clipboard unavailable.");
            try {
                if (CountClipboardFormats() != 0 || !EmptyClipboard())
                    throw new InvalidOperationException("Refusing to replace a nonempty clipboard.");
                SetClipboardData(format, IntPtr.Zero);
                if (GetClipboardOwner() != Handle || !IsClipboardFormatAvailable(format))
                    throw new InvalidOperationException("Could not advertise a delayed PNG.");
            } finally { CloseClipboard(); }
            ready.Set();
            Stopwatch lifetime = Stopwatch.StartNew();
            while (!stopping.WaitOne(5)) {
                if (lifetime.ElapsedMilliseconds > 65000) throw new TimeoutException("Delayed image fixture expired.");
                Application.DoEvents();
            }
        } catch (Exception e) {
            failure = e.Message;
        } finally {
            if (Handle != IntPtr.Zero && GetClipboardOwner() == Handle && OpenClipboard(Handle)) {
                try { if (GetClipboardOwner() == Handle) EmptyClipboard(); }
                finally { CloseClipboard(); }
            }
            if (Handle != IntPtr.Zero) DestroyHandle();
            ready.Set();
            requested.Set();
            rendered.Set();
        }
    }

    protected override void WndProc(ref Message message) {
        if (message.Msg == 0x0305) { // WM_RENDERFORMAT. The requesting process has the clipboard open.
            try {
                if (message.WParam.ToInt64() != format || requested.WaitOne(0))
                    throw new InvalidOperationException("Unexpected clipboard format or duplicate request.");
                Stopwatch clock = Stopwatch.StartNew();
                requested.Set();
                if (!cancelled.WaitOne(20000) || stopping.WaitOne(0))
                    throw new TimeoutException("Cancellation was not confirmed during the read.");
                while (clock.ElapsedMilliseconds < 2000) Thread.Sleep(10);
                IntPtr handle = GlobalAlloc(2, (UIntPtr)(uint)png.Length); // GMEM_MOVEABLE
                if (handle == IntPtr.Zero) throw new OutOfMemoryException();
                try {
                    IntPtr pointer = GlobalLock(handle);
                    if (pointer == IntPtr.Zero) throw new InvalidOperationException("Cannot write synthetic image.");
                    try { Marshal.Copy(png, 0, pointer, png.Length); }
                    finally { GlobalUnlock(handle); }
                    if (SetClipboardData(format, handle) == IntPtr.Zero)
                        throw new InvalidOperationException("Delayed clipboard transfer failed.");
                    handle = IntPtr.Zero; // The system owns the buffer now.
                    DelayMilliseconds = checked((int)clock.ElapsedMilliseconds);
                } finally { if (handle != IntPtr.Zero) GlobalFree(handle); }
            } catch (Exception e) { failure = e.Message; }
            finally { rendered.Set(); }
            message.Result = IntPtr.Zero;
            return;
        }
        if (message.Msg == 0x0306) { // Never leave fixture data on the desktop at teardown.
            message.Result = IntPtr.Zero;
            return;
        }
        base.WndProc(ref message);
    }

    public void Dispose() {
        stopping.Set();
        cancelled.Set();
        if (!thread.Join(5000)) throw new TimeoutException("Delayed clipboard owner did not exit.");
        ready.Dispose();
        requested.Dispose();
        cancelled.Dispose();
        rendered.Dispose();
        stopping.Dispose();
        if (failure != null) throw new InvalidOperationException(failure);
    }
}
