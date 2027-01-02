$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing,System.Windows.Forms
Add-Type -Name ScreenShot -Namespace Consilium -ReferencedAssemblies System,System.Drawing -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();

// Windows PowerShell's Image.Save(string, ...) rejects the verbatim path
// from the admitted GUI profile. Open that exact name without rewriting it.
[DllImport("kernel32.dll", CharSet = CharSet.Unicode, ExactSpelling = true, SetLastError = true)]
private static extern Microsoft.Win32.SafeHandles.SafeFileHandle CreateFileW(
    string path, uint access, uint share, IntPtr security, uint creation, uint flags, IntPtr template);

public static void SavePng(System.Drawing.Bitmap picture, string path) {
    const uint write = 0x40000000, createNew = 1, normal = 0x80;
    using (var file = CreateFileW(path, write, 0, IntPtr.Zero, createNew, normal, IntPtr.Zero)) {
        if (file.IsInvalid) throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        using (var stream = new System.IO.FileStream(file, System.IO.FileAccess.Write)) {
            picture.Save(stream, System.Drawing.Imaging.ImageFormat.Png);
        }
    }
}
'@

function Save-ConsiliumPicture([Drawing.Bitmap]$Picture) {
    [Consilium.ScreenShot]::SavePng($Picture, $env:CONSILIUM_SHOT)
}

function Get-ConsiliumPicture {
    [void][Consilium.ScreenShot]::SetProcessDPIAware()
    $all = [Windows.Forms.SystemInformation]::VirtualScreen
    $picture = [Drawing.Bitmap]::new($all.Width, $all.Height)
    try {
        $paint = [Drawing.Graphics]::FromImage($picture)
        try {
            $paint.CopyFromScreen($all.Location, [Drawing.Point]::Empty, $all.Size)
        } finally { $paint.Dispose() }
        Save-ConsiliumPicture $picture
    } finally { $picture.Dispose() }
}
