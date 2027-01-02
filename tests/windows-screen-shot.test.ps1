# Windows PowerShell 5.1, the same shell used by the app. Exercise only
# the PNG writer with a generated bitmap. Never capture the test desktop.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/../src-tauri/src/screen_shot_windows.ps1"

$old = $env:CONSILIUM_SHOT
$root = Join-Path ([IO.Path]::GetTempPath()) ('consilium shot ' + [guid]::NewGuid())
$picture = [Drawing.Bitmap]::new(5, 3)
try {
    [void][IO.Directory]::CreateDirectory($root)
    if ($root -notmatch '^[A-Za-z]:\\') { throw 'A local Windows temp folder is required.' }
    for ($x = 0; $x -lt 5; $x++) {
        for ($y = 0; $y -lt 3; $y++) {
            $picture.SetPixel($x, $y, [Drawing.Color]::FromArgb(255, 30 * $x, 80 * $y, 190))
        }
    }

    foreach ($kind in 'ordinary', 'canonical') {
        $file = Join-Path $root ($kind + '.png')
        # fs::canonicalize in profile_instance.rs supplies the GUI's verbatim path.
        $env:CONSILIUM_SHOT = if ($kind -eq 'canonical') { '\\?\' + $file } else { $file }
        Save-ConsiliumPicture $picture
        $saved = [Drawing.Bitmap]::new($file)
        try {
            if ($saved.RawFormat.Guid -ne [Drawing.Imaging.ImageFormat]::Png.Guid -or
                $saved.Width -ne 5 -or $saved.Height -ne 3) { throw 'Unexpected image or dimensions.' }
            for ($x = 0; $x -lt 5; $x++) {
                for ($y = 0; $y -lt 3; $y++) {
                    if ($saved.GetPixel($x, $y).ToArgb() -ne $picture.GetPixel($x, $y).ToArgb()) {
                        throw 'Unexpected pixel in saved PNG.'
                    }
                }
            }
        } finally { $saved.Dispose() }
        Write-Output "Verified all 15 pixels in the $kind Windows path."
    }
} finally {
    $picture.Dispose()
    $env:CONSILIUM_SHOT = $old
    if ([IO.Directory]::Exists($root)) { [IO.Directory]::Delete($root, $true) }
}
