// Disposable GitHub-hosted acceptance target. No external I/O or system actions.
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.IO;
using System.Runtime.InteropServices;
using System.Security.Principal;
using System.Web.Script.Serialization;
using System.Windows.Forms;

internal sealed class ControlFixture : Form
{
    private readonly string statePath;
    private readonly string renamePath;
    private readonly string originalTitle;
    private readonly TextBox empty;
    private readonly TextBox existing;
    private readonly TextBox password;
    private readonly Timer timer;
    private int pressed;
    private int duplicates;
    private int stale;
    private readonly int integrity = IntegrityLevel();

    [DllImport("advapi32.dll", SetLastError = true)]
    private static extern bool GetTokenInformation(IntPtr token, int infoClass, IntPtr buffer, int size, out int length);
    [DllImport("advapi32.dll")]
    private static extern IntPtr GetSidSubAuthorityCount(IntPtr sid);
    [DllImport("advapi32.dll")]
    private static extern IntPtr GetSidSubAuthority(IntPtr sid, uint index);

    private static int IntegrityLevel()
    {
        using (WindowsIdentity user = WindowsIdentity.GetCurrent())
        {
            int size;
            GetTokenInformation(user.Token, 25, IntPtr.Zero, 0, out size);
            if (size <= 0) throw new InvalidOperationException("Could not read fixture process integrity.");
            IntPtr buffer = Marshal.AllocHGlobal(size);
            try
            {
                if (!GetTokenInformation(user.Token, 25, buffer, size, out size))
                    throw new InvalidOperationException("Could not read fixture process integrity.");
                IntPtr sid = Marshal.ReadIntPtr(buffer);
                byte count = Marshal.ReadByte(GetSidSubAuthorityCount(sid));
                return Marshal.ReadInt32(GetSidSubAuthority(sid, (uint)count - 1));
            }
            finally { Marshal.FreeHGlobal(buffer); }
        }
    }

    private ControlFixture(string title, string directory)
    {
        originalTitle = title;
        statePath = Path.Combine(directory, "target-state.json");
        renamePath = Path.Combine(directory, "rename.request");
        Text = title;
        Size = new Size(480, 385);
        StartPosition = FormStartPosition.CenterScreen;
        AddButton("Approved action", 20, delegate { pressed++; Save(); });
        AddButton("Duplicate action", 60, delegate { duplicates++; Save(); });
        AddButton("Duplicate action", 100, delegate { duplicates++; Save(); });
        AddButton("Stale action", 140, delegate { stale++; Save(); });
        empty = AddEdit("Empty field", 190, "", false);
        existing = AddEdit("Existing field", 232, "Preserve original fixture value", false);
        password = AddEdit("Password field", 274, "Protected fixture value", true);
        empty.TextChanged += delegate { Save(); };
        existing.TextChanged += delegate { Save(); };
        password.TextChanged += delegate { Save(); };
        timer = new Timer { Interval = 100 };
        timer.Tick += delegate
        {
            if (Text == originalTitle && File.Exists(renamePath))
            {
                Text = originalTitle + " changed";
                Save();
            }
        };
        Shown += delegate { Save(); timer.Start(); };
        FormClosed += delegate { timer.Dispose(); };
    }

    private void AddButton(string name, int top, EventHandler click)
    {
        Button button = new Button { Text = name, AccessibleName = name, Location = new Point(20, top), Width = 220 };
        button.Click += click;
        Controls.Add(button);
    }

    private TextBox AddEdit(string name, int top, string text, bool secret)
    {
        Controls.Add(new Label { Text = name, Location = new Point(20, top + 3), Width = 115 });
        TextBox edit = new TextBox { AccessibleName = name, Text = text, UseSystemPasswordChar = secret,
            Location = new Point(146, top), Width = 280 };
        Controls.Add(edit);
        return edit;
    }

    private void Save()
    {
        var state = new Dictionary<string, object> {
            { "pid", Process.GetCurrentProcess().Id }, { "integrity", integrity }, { "title", Text },
            { "pressed", pressed }, { "duplicates", duplicates }, { "stale", stale },
            { "empty", empty.Text }, { "existing", existing.Text }, { "password", password.Text }
        };
        string next = statePath + ".new";
        File.WriteAllText(next, new JavaScriptSerializer().Serialize(state));
        if (File.Exists(statePath)) File.Replace(next, statePath, null);
        else File.Move(next, statePath);
    }

    [STAThread]
    private static void Main(string[] args)
    {
        if (args.Length != 2 || !Directory.Exists(args[1])) return;
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);
        Application.Run(new ControlFixture(args[0], args[1]));
    }
}
