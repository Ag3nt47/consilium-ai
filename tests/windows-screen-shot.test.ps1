# Windows PowerShell 5.1, the same shell used by the app. Exercise only
# the PNG writer with a generated bitmap. Never capture the test desktop.
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot/../src-tauri/src/screen_shot_windows.ps1"

$old = $env:CONSILIUM_SHOT
$root = Join-Path ([IO.Path]::GetTempPath()) ('consilium shot ' + [char]0x03A9 + ' ' + [guid]::NewGuid())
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
        # The writer owns only a new file. A pre-existing destination must survive.
        $before = [IO.File]::ReadAllBytes($file)
        try {
            Save-ConsiliumPicture $picture
            throw 'A second save replaced the existing PNG.'
        } catch {
            $cause = $_.Exception.GetBaseException()
            if ($cause -isnot [ComponentModel.Win32Exception] -or $cause.NativeErrorCode -ne 80) { throw }
        }
        if ([Convert]::ToBase64String($before) -cne [Convert]::ToBase64String([IO.File]::ReadAllBytes($file))) {
            throw 'The rejected save changed the PNG.'
        }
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
        Write-Output "Verified exclusive creation and all 15 pixels in the $kind Windows path."
    }
} finally {
    $picture.Dispose()
    $env:CONSILIUM_SHOT = $old
    if ([IO.Directory]::Exists($root)) { [IO.Directory]::Delete($root, $true) }
}
