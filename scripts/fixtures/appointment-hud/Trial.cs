// Hosted Windows only. Load the published output of the unmodified Aurelia candidate.
// Exercise registered shortcuts and the native consent dialog on a disposable runner.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Globalization;
using System.IO;
using System.Linq;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using System.Threading;
using System.Threading.Tasks;
using System.Windows.Forms;
using Microsoft.Win32.SafeHandles;

internal static class Trial
{
    private const string Person = "Alex Morgan";
    private const string Place = "123 Example St, Sample City, CO";
    private const string PrivateContact = "alex.morgan@example.com\r\n719-555-0194";
    private static readonly DateTime Start = new(2030, 12, 17, 14, 30, 0);
    private const string ShaSetting = "AURELIA_CONSILIUM_PROVIDER_SHA256";
    private const BindingFlags Hidden = BindingFlags.Instance | BindingFlags.NonPublic;

    [DllImport("user32.dll")] private static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] private static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] private static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32.dll")] private static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);

    // Observe the real WM_HOTKEY on the HUD's message window. Never consume or post it.
    private sealed class ShortcutReceipt(IntPtr target, Keys key) : IMessageFilter
    {
        public int Count { get; private set; }
        public bool PreFilterMessage(ref Message message)
        {
            long chord = message.LParam.ToInt64();
            if (message.Msg == 0x0312 && message.HWnd == target && message.WParam == new IntPtr(1) &&
                (chord & 0x000f) == 7 && ((chord >> 16) & 0xffff) == (int)key)
                Count++;
            return false;
        }
    }

    // A private job counts even short-lived children. Start Notepad before joining it.
    [StructLayout(LayoutKind.Sequential)]
    private struct Accounting
    {
        public long User, Kernel, PeriodUser, PeriodKernel;
        public uint Faults, Total, Active, Terminated;
    }

    [DllImport("kernel32.dll", EntryPoint = "CreateJobObjectW", SetLastError = true)]
    private static extern SafeFileHandle CreateJobObject(IntPtr attributes, IntPtr name);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool AssignProcessToJobObject(SafeFileHandle job, IntPtr process);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool QueryInformationJobObject(SafeFileHandle job, int kind,
        out Accounting info, int length, IntPtr returned);

    private static void Require(bool condition, string message)
    {
        if (!condition) throw new InvalidOperationException(message);
    }

    private static async Task WaitFor(string what, Func<bool> ready)
    {
        var watch = Stopwatch.StartNew();
        while (!ready())
        {
            if (watch.Elapsed.TotalSeconds > 18) throw new TimeoutException(what);
            await Task.Delay(50);
        }
    }

    private static IEnumerable<Control> Descendants(Control root) =>
        root.Controls.Cast<Control>().SelectMany(child => Descendants(child).Prepend(child));

    private static Button ValidateConsent(Form dialog, bool approve)
    {
        var fields = new Dictionary<string, string>
        {
            ["Person"] = Person,
            ["Place"] = Place,
            ["Start with UTC offset"] = new DateTimeOffset(Start).ToString("yyyy-MM-dd HH:mm:sszzz", CultureInfo.InvariantCulture)
        };
        var controls = Descendants(dialog).ToArray();
        Require(dialog.Visible && dialog.Modal && dialog.Text == "Share appointment with Consilium?",
            "Wrong share dialog.");
        foreach (var input in controls.OfType<TextBox>())
            Require(input.Visible && input.ReadOnly && fields.Remove(input.AccessibleName!, out var value)
                && input.Text == value, "Unexpected consent field.");
        Require(fields.Count == 0 && !controls.Any(c => c.Text.Contains("@") || c.Text.Contains("555-0194")),
            "Consent field missing or local contact details disclosed.");
        var buttons = controls.OfType<Button>().Where(b => b.Visible && b.Enabled).ToArray();
        var cancel = buttons.Single(b => b.Text == "Cancel");
        var share = buttons.Single(b => b.Text == "Share once");
        Require(buttons.Length == 2 && dialog.AcceptButton == cancel && dialog.CancelButton == cancel,
            "Consent did not default to Cancel.");
        return approve ? share : cancel;
    }

    private static Form[] Cards() => Application.OpenForms.Cast<Form>()
        .Where(f => f.GetType().Name == "AppointmentCard" && f.Visible).ToArray();

    private static void CheckCards(bool shared)
    {
        var expected = new Dictionary<string, string>
        {
            ["Calendar"] = "Sync with " + Person + "\r\n" + Start.ToString("ddd, MMM d, yyyy 'at' HH:mm", CultureInfo.InvariantCulture),
            ["Map"] = Place,
            ["Contact"] = shared ? Person : Person + "\r\n" + PrivateContact
        };
        var cards = Cards();
        Require(cards.Length == 3 && cards.Select(f => f.Bounds).Distinct().Count() == 3,
            "Expected three separate visible appointment windows.");
        foreach (var card in cards)
        {
            var labels = card.Controls.OfType<Label>().Where(c => c.Visible).ToArray();
            string heading = labels.Single(l => l.Dock == DockStyle.Top).Text;
            string body = labels.Single(l => l.Dock == DockStyle.Fill).Text.TrimEnd('\r', '\n');
            Require(labels.Length == 2 && card.Text == "Aurelia | " + heading &&
                expected.Remove(heading, out var value) && value == body, "Wrong appointment card or origin.");
        }
    }

    private static async Task Exercise(ApplicationContext hud, Process editor, string exe, string digest)
    {
        using var job = CreateJobObject(IntPtr.Zero, IntPtr.Zero);
        using var host = Process.GetCurrentProcess();
        Require(!job.IsInvalid && AssignProcessToJobObject(job, host.Handle), "Cannot count child processes.");
        bool Settled(uint children)
        {
            Require(QueryInformationJobObject(job, 1, out var info, Marshal.SizeOf<Accounting>(), IntPtr.Zero),
                "Job accounting failed.");
            Require(info.Total == children + 1, "Unexpected number of provider launches.");
            return info.Active == 1;
        }

        IntPtr window = editor.MainWindowHandle;
        Require(window != IntPtr.Zero, "Missing the isolated Notepad window.");
        SetForegroundWindow(window);
        await WaitFor("Initial editor focus", () => GetForegroundWindow() == window);
        object? Field(string name) => hud.GetType().GetField(name, Hidden)!.GetValue(hud);
        async Task Press(Keys key)
        {
            var shortcut = (NativeWindow)Field(key == Keys.F10 ? "shareShortcut" : "hotkey")!;
            Require((key == Keys.F10 || key == Keys.F12) && shortcut.Handle != IntPtr.Zero &&
                shortcut.GetType().GetProperty("Registered")!.GetValue(shortcut) is true,
                "The HUD did not register the requested shortcut.");
            void CheckEditor()
            {
                Require(!editor.HasExited && GetForegroundWindow() == window &&
                    GetWindowThreadProcessId(window, out var pid) != 0 && pid == (uint)editor.Id,
                    "Only the synthetic Notepad window may receive keyboard input.");
            }

            var receipt = new ShortcutReceipt(shortcut.Handle, key);
            Application.AddMessageFilter(receipt);
            try
            {
                CheckEditor();
                try
                {
                    foreach (var modifier in new[] { Keys.ControlKey, Keys.Menu, Keys.ShiftKey })
                        keybd_event((byte)modifier, 0, 0, UIntPtr.Zero);
                    CheckEditor();
                    keybd_event((byte)key, 0, 0, UIntPtr.Zero);
                }
                finally
                {
                    foreach (var released in new[] { key, Keys.ShiftKey, Keys.Menu, Keys.ControlKey })
                        keybd_event((byte)released, 0, 2, UIntPtr.Zero);
                }
                await WaitFor("Registered shortcut " + key, () => receipt.Count > 0);
                Require(receipt.Count == 1, "Duplicate shortcut delivery.");
                Console.WriteLine($"PASS: HUD received Ctrl+Alt+Shift+{key} from the foreground editor.");
            }
            finally { Application.RemoveMessageFilter(receipt); }
        }

        var toggle = (ToolStripMenuItem)Field("toggle")!;
        Require(toggle.Text == "Enable HUD", "Expected a paused HUD.");
        toggle.PerformClick();
        await WaitFor("Notepad local preview", () => Cards().Length == 3);
        CheckCards(false);
        Require(Settled(0), "Local preview started a provider.");
        Console.WriteLine("PASS: native Notepad and three local previews, no provider.");

        uint launches = 0;
        async Task Share(string stage, bool approve, bool shared)
        {
            Console.WriteLine("Testing " + stage);
            Require(!editor.HasExited && GetForegroundWindow() == window && Field("shareAttempt") is null,
                "Wrong editor or previous attempt still pending.");
            await Press(Keys.F10);
            Form? Dialog() => Application.OpenForms.Cast<Form>()
                .SingleOrDefault(f => f.GetType().Name == "AppointmentShareDialog" && f.Visible);
            await WaitFor("Share dialog for " + stage, () => Dialog() != null);
            var button = ValidateConsent(Dialog()!, approve);
            Require(Settled(launches), "Provider launched before consent.");
            button.PerformClick();
            SetForegroundWindow(window);
            await WaitFor("Share completion for " + stage, () => Field("shareAttempt") is null);
            if (shared) launches++;
            await WaitFor("Provider exit for " + stage, () => Settled(launches));
            await WaitFor("Visible cards for " + stage, () => Cards().Length == 3);
            Require((Field("displayedShare") != null) == shared && GetForegroundWindow() == window,
                "Wrong share state or lost editor focus.");
            CheckCards(shared);
            Console.WriteLine($"PASS: {stage}, provider starts {launches}, active children 0, " +
                (shared ? "three matching shared cards." : "three local cards only."));
        }

        await Share("default cancellation", false, false);
        // Observe the actual startup failures. A stale editor or a silent no-op cannot pass.
        int wrongDigest = 0, unavailable = 0;
        void Observe(object? sender, System.Runtime.ExceptionServices.FirstChanceExceptionEventArgs e)
        {
            if (e.Exception is InvalidDataException { Message: "The Consilium executable does not match its expected SHA-256." })
                Interlocked.Exchange(ref wrongDigest, 1);
            if (e.Exception is IOException io && io.HResult == unchecked((int)0x80070020) &&
                io.Message.Contains(exe, StringComparison.OrdinalIgnoreCase))
                Interlocked.Exchange(ref unavailable, 1);
        }
        AppDomain.CurrentDomain.FirstChanceException += Observe;
        try
        {
            Environment.SetEnvironmentVariable(ShaSetting, (digest[0] == '0' ? "1" : "0") + digest[1..]);
            await Share("decline mismatched executable digest", true, false);
            Require(Volatile.Read(ref wrongDigest) == 1, "Missing HUD digest refusal.");
            Environment.SetEnvironmentVariable(ShaSetting, digest);
            await Share("approved installed provider", true, true);
            using (File.Open(exe, FileMode.Open, FileAccess.Read, FileShare.None))
            {
                await Share("installed provider temporarily unavailable", true, false);
                Require(Volatile.Read(ref unavailable) == 1, "Missing executable sharing violation.");
            }
            await Share("new consent after recovery", true, true);
        }
        finally
        {
            AppDomain.CurrentDomain.FirstChanceException -= Observe;
            Environment.SetEnvironmentVariable(ShaSetting, digest);
        }
        await Press(Keys.F12);
        await WaitFor("Emergency pause", () => toggle.Text == "Enable HUD");
        Require(Cards().Length == 0 && Field("displayedShare") == null && Settled(2), "Pause left a card or process.");
        Console.WriteLine("PASS: HUD paused with no cards or provider left.");
        await Press(Keys.F10);
        Require(toggle.Text == "Enable HUD" && Field("shareAttempt") is null && Field("displayedShare") is null &&
            !Application.OpenForms.Cast<Form>().Any(f => f.Visible && f.Modal) && Cards().Length == 0 && Settled(2),
            "Paused HUD accepted sharing.");
        Console.WriteLine("PASS: Share while paused opened no dialog, card or provider.");
    }

    [STAThread]
    private static int Main(string[] args)
    {
        Require(OperatingSystem.IsWindows() && Environment.UserInteractive &&
            Environment.GetEnvironmentVariable("GITHUB_ACTIONS") == "true" &&
            Environment.GetEnvironmentVariable("RUNNER_OS") == "Windows" &&
            Environment.GetEnvironmentVariable("RUNNER_ENVIRONMENT") == "github-hosted" &&
            Environment.GetEnvironmentVariable("GITHUB_REPOSITORY") == "Ag3nt47/consilium-ai" &&
            args.Length == 2 && Process.GetProcessesByName("notepad").Length == 0 &&
            Process.GetProcessesByName("consilium").Length == 0 && Process.GetProcessesByName("Aurelia.Hud").Length == 0,
            "Clean hosted desktop required.");
        string exe = Path.GetFullPath(Environment.GetEnvironmentVariable("AURELIA_CONSILIUM_PROVIDER_PATH")!);
        string digest = Environment.GetEnvironmentVariable(ShaSetting)!;
        Require(Convert.ToHexString(SHA256.HashData(File.ReadAllBytes(exe))) == digest, "Installed file changed.");
        string file = Path.Combine(args[1], "synthetic-appointment.txt");
        using (var writer = new StreamWriter(File.Open(file, FileMode.CreateNew, FileAccess.Write)))
            writer.Write("Tuesday, Dec 17, 2030 at 14:30 with " + Person + "\r\n" +
                PrivateContact.Replace("\r\n", " | ") + "\r\nat " + Place + ".");
        Application.SetHighDpiMode(HighDpiMode.PerMonitorV2);
        Application.EnableVisualStyles();
        Application.SetUnhandledExceptionMode(UnhandledExceptionMode.ThrowException);
        var assembly = Assembly.LoadFrom(args[0]);
        using var hud = (ApplicationContext)Activator.CreateInstance(assembly.GetType("Hud", true)!, new object[] { true })!;
        using var editor = Process.Start(new ProcessStartInfo(Path.Combine(Environment.SystemDirectory, "notepad.exe"))
            { UseShellExecute = false, ArgumentList = { file } })!;
        bool passed = false;
        try
        {
            Require(editor.WaitForInputIdle(10000), "Notepad did not start.");
            using var start = new System.Windows.Forms.Timer { Interval = 250 };
            start.Tick += async (_, _) =>
            {
                start.Stop();
                try { await Exercise(hud, editor, exe, digest); passed = true; }
                catch (Exception error) { Console.Error.WriteLine(error); }
                finally
                {
                    foreach (var form in Application.OpenForms.Cast<Form>().Where(f => f.Modal).ToArray()) form.Close();
                    hud.ExitThread();
                }
            };
            start.Start();
            Application.Run(hud);
        }
        finally
        {
            if (!editor.HasExited) editor.CloseMainWindow();
            if (!editor.WaitForExit(5000))
            {
                editor.Kill();
                throw new InvalidOperationException("The disposable Notepad process failed to close.");
            }
        }
        Require(editor.ExitCode == 0, "Notepad exited with an error.");
        return passed ? 0 : 1;
    }
}
