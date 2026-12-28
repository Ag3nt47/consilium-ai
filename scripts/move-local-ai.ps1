# Preview by default. Use -Apply only after reviewing the preview.
[CmdletBinding()]
param(
    [Parameter(Mandatory, Position = 0)]
    [ValidateSet('move', 'restore')]
    [string] $Action,
    [Parameter(Mandatory, Position = 1)]
    [string] $Model,
    [Parameter(Mandatory, Position = 2)]
    [string] $Folder,
    [Alias('-apply')]
    [switch] $Apply
)

$ErrorActionPreference = 'Stop'
$cli = Get-Command -Name consilium -CommandType Application -ErrorAction Stop | Select-Object -First 1
# The Windows launcher forwards arguments through cmd.exe, which expands shell metacharacters.
if ($cli.Extension -in '.cmd', '.bat' -and ($Model + $Folder) -match '[&|<>^%!"()\r\n]') {
    throw 'Use a simple folder name or run consilium.exe model-archive directly for special characters.'
}
$arguments = @('model-archive', $Action.ToLowerInvariant(), $Model, $Folder)
if ($Apply) { $arguments += '--apply' }
# Keep the native process in a pipeline so PowerShell waits for the Windows GUI executable too.
& $cli.Source @arguments | Write-Output
exit $LASTEXITCODE
