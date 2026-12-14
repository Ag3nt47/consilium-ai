param(
    [Parameter(Mandatory)][long]$Window,
    [Parameter(Mandatory)][int]$ConsiliumPid,
    [Parameter(Mandatory)][ValidateSet('probe', 'export', 'destination')][string]$Action,
    [string]$Destination
)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

$root = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$Window)
if ($null -eq $root -or $root.Current.ProcessId -ne $ConsiliumPid) { throw 'Main window ownership changed.' }
$scope = [System.Windows.Automation.TreeScope]::Descendants
$name = [System.Windows.Automation.AutomationElement]::NameProperty
$type = [System.Windows.Automation.AutomationElement]::ControlTypeProperty
$buttonType = [System.Windows.Automation.ControlType]::Button

function Find-Button([string]$Label) {
    $matchesName = [System.Windows.Automation.PropertyCondition]::new(
        $name, $Label, [System.Windows.Automation.PropertyConditionFlags]::IgnoreCase)
    $isButton = [System.Windows.Automation.PropertyCondition]::new($type, $buttonType)
    $condition = [System.Windows.Automation.AndCondition]::new($matchesName, $isButton)
    return $root.FindFirst($scope, $condition)
}

function Invoke-Button($Button) {
    $invokePattern = $Button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
    $invokePattern.Invoke()
}

if ($Action -eq 'destination') {
    $valueProperty = [System.Windows.Automation.AutomationElement]::IsValuePatternAvailableProperty
    $hasValue = [System.Windows.Automation.PropertyCondition]::new($valueProperty, $true)
    $candidates = @($root.FindAll($scope, $hasValue))
    $observed = @()
    $file = [IO.Path]::GetFileName($Destination)
    $stem = [IO.Path]::GetFileNameWithoutExtension($Destination)
    foreach ($element in $candidates) {
        $pattern = $null
        if (-not $element.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
            continue
        }
        $label = $element.Current.Name
        $value = $pattern.Current.Value
        $observed += @{name=$label; hasFixtureName=($value -eq $file -or $value -eq $stem); readOnly=$pattern.Current.IsReadOnly}
        if ($pattern.Current.IsReadOnly -or (
                $value -ne $file -and $value -ne $stem -and $label -notmatch '^File\s*name:?$')) {
            continue
        }
        $pattern.SetValue($Destination)
        if ($pattern.Current.Value -ceq $Destination) {
            @{set=$true} | ConvertTo-Json -Compress
            exit 0
        }
    }
    $address = @($root.FindAll($scope, [System.Windows.Automation.Condition]::TrueCondition) |
        ForEach-Object { $_.Current.Name } | Where-Object { $_ -match '^Address:\s*.+$' } |
        Select-Object -First 1)
    $folder = ''
    if ($address.Count -eq 1) {
        $displayPath = ($address[0] -replace '^Address:\s*', '').Trim()
        if ([IO.Path]::IsPathRooted($displayPath) -and (Test-Path -LiteralPath $displayPath -PathType Container)) {
            $folder = $displayPath
        } elseif ($displayPath -eq 'Documents') {
            $folder = [Environment]::GetFolderPath('MyDocuments')
        } elseif ($displayPath -eq 'Desktop') {
            $folder = [Environment]::GetFolderPath('Desktop')
        } elseif ($displayPath -eq 'Downloads') {
            $folder = Join-Path $env:USERPROFILE 'Downloads'
        }
    }
    @{set=$false; folder=$folder; address=($address -join ''); controls=$observed} |
        ConvertTo-Json -Compress -Depth 4
    exit 0
}

$cardTitle = 'Hosted Windows Save Probe'
$export = Find-Button 'Export'
$copy = Find-Button 'Copy source'
$names = @($root.FindAll($scope, [System.Windows.Automation.Condition]::TrueCondition) |
    ForEach-Object { $_.Current.Name } | Where-Object { $_ } | Select-Object -First 90)
if ($null -eq $export -or $null -eq $copy) {
    $chatMatch = [System.Windows.Automation.PropertyCondition]::new($name, $cardTitle)
    $chat = $root.FindFirst($scope, $chatMatch)
    if ($chat -and $Action -eq 'probe') {
        $walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
        foreach ($attempt in 1..4) {
            if ($null -eq $chat) { break }
            $pattern = $null
            if ($chat.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
                $pattern.Invoke()
                break
            }
            $chat = $walker.GetParent($chat)
        }
    }
    @{ready=$false; names=($names | Select-Object -First 45)} | ConvertTo-Json -Compress -Depth 3
    exit 0
}
$enabled = $export.Current.IsEnabled
if ($Action -eq 'export' -and $enabled) {
    Invoke-Button $export
}
$status = @($names | Where-Object { $_ -match "^Saved consilium-material-cancel-hosted|^Couldn't export:" })
@{ready=$enabled; status=($status -join '; ')} | ConvertTo-Json -Compress
