$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing,System.Windows.Forms
Add-Type -Name ScreenShot -Namespace Consilium -MemberDefinition @'
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
'@

function Save-ConsiliumPicture([Drawing.Bitmap]$Picture) {
    $Picture.Save($env:CONSILIUM_SHOT, [Drawing.Imaging.ImageFormat]::Png)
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
