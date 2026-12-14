using System.Text.Json;
using Microsoft.Web.WebView2.Core;
using Microsoft.Web.WebView2.WinForms;

if (args.Length != 2)
{
    Console.Error.WriteLine("UsageProof <demo dist> <fixture JS>");
    return 2;
}

return UsageProof.Run(args[0], args[1]);

static class UsageProof
{
    [STAThread]
    public static int Run(string dist, string fixture)
    {
        // A new STA thread also works when this method is called by a top-level .NET entry point.
        var result = 1;
        var thread = new Thread(() => result = RunForm(Path.GetFullPath(dist), Path.GetFullPath(fixture)));
        thread.SetApartmentState(ApartmentState.STA);
        thread.Start();
        thread.Join();
        return result;
    }

    private static int RunForm(string dist, string fixture)
    {
        var result = 1;
        using var form = new Form
        {
            Text = "Consilium usage test",
            StartPosition = FormStartPosition.CenterScreen,
            ClientSize = new Size(1260, 760),
            AutoScaleMode = AutoScaleMode.None,
        };
        using var webView = new WebView2 { Dock = DockStyle.Fill };
        using var watchdog = new System.Windows.Forms.Timer { Interval = 90_000 };
        form.Controls.Add(webView);
        watchdog.Tick += (_, _) =>
        {
            Console.Error.WriteLine("The native WebView2 usage test timed out.");
            form.Close();
        };
        form.Shown += async (_, _) =>
        {
            watchdog.Start();
            try
            {
                var data = Path.Combine(Path.GetTempPath(), "consilium-wv2-usage-" + Guid.NewGuid().ToString("N"));
                var environment = await CoreWebView2Environment.CreateAsync(userDataFolder: data);
                await webView.EnsureCoreWebView2Async(environment);
                var core = webView.CoreWebView2;
                Console.WriteLine("WebView2 runtime " + environment.BrowserVersionString);
                core.SetVirtualHostNameToFolderMapping("consilium-test.invalid", dist, CoreWebView2HostResourceAccessKind.Deny);
                await core.CallDevToolsProtocolMethodAsync(
                    "Emulation.setDeviceMetricsOverride",
                    """{"width":1260,"height":760,"deviceScaleFactor":1,"mobile":false}""");
                await Navigate(core, "https://consilium-test.invalid/index.html");
                var native = await Eval(core, "(async () => { " + File.ReadAllText(fixture) + "\n })()");
                Console.WriteLine(native.GetString());

                await Navigate(core, "https://consilium-test.invalid/index.html?pointer=1");
                var target = await Eval(core, """
(async () => {
    const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
    for (let i = 0; i < 100 && !document.querySelector(".agent-gpt .usage-reset"); i++) await sleep(100);
    const root = document.querySelector(".agents");
    root.style.width = "230px";
    if (root.getBoundingClientRect().width !== 230) throw Error("Expected the same 230px width as the Mac fixture");
    const track = root.querySelector(".agent-gpt .usage-track");
    track.scrollIntoView({block: "nearest"});
    await sleep(300);
    const box = track.getBoundingClientRect();
    const x = Math.round(box.left + box.width / 2);
    const y = Math.round(box.top + box.height / 2);
    if (!track.contains(document.elementFromPoint(x, y))) throw Error("The usage bar is covered");
    const visible = document.querySelectorAll(".hover-tip.show").length;
    if (visible !== 0) throw Error("A tooltip was visible before pointing at the bar");
    return { x, y, width: root.getBoundingClientRect().width };
})()
""");
                await Capture(core, "usage-before-hover.png");

                await core.CallDevToolsProtocolMethodAsync("Input.dispatchMouseEvent", JsonSerializer.Serialize(new
                {
                    type = "mouseMoved",
                    x = target.GetProperty("x").GetInt32(),
                    y = target.GetProperty("y").GetInt32(),
                }));
                var popup = await Eval(core, """
(async () => {
    const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
    await sleep(1050);
    const track = document.querySelector(".agent-gpt .usage-track");
    const expected = track.closest(".usage-row").getAttribute("data-tip");
    const tips = [...document.querySelectorAll(".hover-tip.show")];
    if (tips.length !== 1 || tips[0].textContent !== expected) throw Error("Expected exactly one visible weekly row tooltip");
    for (let item = track; item; item = item.parentElement) {
        if (item.getAttribute("title")) throw Error("A native ancestor title could compete with the usage tooltip");
    }
    return tips[0].textContent;
})()
""");
                await Capture(core, "usage-during-hover.png");
                Console.WriteLine("At 230px, a real WebView2 pointer movement showed one tooltip: " + popup.GetString());
                result = 0;
            }
            catch (Exception error)
            {
                Console.Error.WriteLine(error);
            }
            finally
            {
                watchdog.Stop();
                form.Close();
            }
        };
        Application.Run(form);
        return result;
    }

    private static async Task Navigate(CoreWebView2 core, string address)
    {
        var loaded = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        void OnNavigation(object? sender, CoreWebView2NavigationCompletedEventArgs e)
        {
            if (e.IsSuccess) loaded.TrySetResult();
            else loaded.TrySetException(new InvalidOperationException("WebView2 navigation failed: " + e.WebErrorStatus));
        }
        core.NavigationCompleted += OnNavigation;
        try
        {
            core.Navigate(address);
            await loaded.Task;
        }
        finally
        {
            core.NavigationCompleted -= OnNavigation;
        }
    }

    private static async Task<JsonElement> Eval(CoreWebView2 core, string expression)
    {
        var payload = JsonSerializer.Serialize(new { expression, returnByValue = true, awaitPromise = true });
        using var response = JsonDocument.Parse(await core.CallDevToolsProtocolMethodAsync("Runtime.evaluate", payload));
        if (response.RootElement.TryGetProperty("exceptionDetails", out var error))
        {
            throw new InvalidOperationException("WebView2 test script failed: " + error);
        }
        return response.RootElement.GetProperty("result").GetProperty("value").Clone();
    }

    private static async Task Capture(CoreWebView2 core, string path)
    {
        await using var image = File.Create(path);
        await core.CapturePreviewAsync(CoreWebView2CapturePreviewImageFormat.Png, image);
    }
}
