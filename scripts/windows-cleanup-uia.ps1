param(
    [Parameter(Mandatory)][int]$AppPid,
    [Parameter(Mandatory)][ValidateSet('select','reject','request','approve','close')][string]$Step
)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or $env:RUNNER_OS -ne 'Windows') {
    throw 'Cleanup UI Automation requires a disposable hosted Windows runner.'
}
$app = Get-Process -Id $AppPid
if ($app.Path -ne (Join-Path $env:LOCALAPPDATA 'Consilium\consilium.exe')) { throw 'Unexpected executable.' }
if ($Step -eq 'close') {
    if (!$app.CloseMainWindow() -or !$app.WaitForExit(15000)) { throw 'Cannot close the installed window normally.' }
    exit 0
}

Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes,System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class CleanupFocus {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
}
'@
$descendants = [Windows.Automation.TreeScope]::Descendants
$button = [Windows.Automation.ControlType]::Button
$checkbox = [Windows.Automation.ControlType]::CheckBox

function Wait-Until([scriptblock]$Read, [string]$Description) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        try {
            $found = & $Read
            if ($found) { return $found }
        } catch [Windows.Automation.ElementNotAvailableException] {
            # React may replace the control while the list refreshes.
        }
        Start-Sleep -Milliseconds 200
    } while ($clock.Elapsed.TotalSeconds -lt 45)
    throw "Timed out waiting for $Description."
}

$window = Wait-Until {
    $app.Refresh()
    if ($app.HasExited) { throw 'Application exited during cleanup.' }
    if ($app.MainWindowTitle -eq 'Consilium' -and $app.MainWindowHandle -ne [IntPtr]::Zero) {
        return $app.MainWindowHandle
    }
} 'installed Consilium window'

function Get-Root {
    $app.Refresh()
    if ($app.HasExited -or $app.MainWindowHandle -ne $window) { throw 'Window changed during cleanup.' }
    [Windows.Automation.AutomationElement]::FromHandle($window)
}

function Find-Controls($Type, $Scope = $null) {
    if (!$Scope) { $Scope = Get-Root }
    $condition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, $Type)
    $Scope.FindAll($descendants, $condition)
}

function Find-Text([string]$Name, $Scope = $null) {
    if (!$Scope) { $Scope = Get-Root }
    $condition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::NameProperty, $Name,
        [Windows.Automation.PropertyConditionFlags]::IgnoreCase)
    $Scope.FindFirst($descendants, $condition)
}

function Press([string]$Pattern, $Scope = $null) {
    $control = Wait-Until {
        $matchesFound = @(Find-Controls $button $Scope | Where-Object { $_.Current.Name -match $Pattern -and $_.Current.IsEnabled })
        if ($matchesFound.Count -eq 1) { return $matchesFound[0] }
    } "one enabled button matching $Pattern"
    $invoke = $null
    if ($control.TryGetCurrentPattern([Windows.Automation.InvokePattern]::Pattern, [ref]$invoke)) {
        $invoke.Invoke()
        return
    }
    # WebView2 can expose the Control Room dialog opener without InvokePattern.
    # Never send a keystroke to a different target, or for the approval itself.
    if ($Scope -or $Step -eq 'approve') { throw "Cannot invoke the scoped control $Pattern." }
    [void][CleanupFocus]::SetForegroundWindow($window)
    $control.SetFocus()
    [void](Wait-Until {
        $focused = [Windows.Automation.AutomationElement]::FocusedElement
        $focused -and [Windows.Automation.Automation]::Compare($control, $focused) -and
            [CleanupFocus]::GetForegroundWindow() -eq $window
    } "focus on the installed $Pattern control")
    [Windows.Forms.SendKeys]::SendWait('{ENTER}')
}

function Find-Choice([string]$Name) {
    $pattern = '^' + [regex]::Escape($Name) + '\s*(A copy of a project|A branch in .+)$'
    $items = @(Find-Controls $checkbox | Where-Object { $_.Current.IsEnabled -and $_.Current.Name -match $pattern })
    if ($items.Count -eq 1) { return $items[0].GetCurrentPattern([Windows.Automation.TogglePattern]::Pattern) }
}

function Select-Fixture {
    $picks = @('clean','late','consilium/night-merged','consilium/night-moved')
    foreach ($name in ($picks + 'spare')) {
        $choice = Wait-Until { Find-Choice $name } "checkbox for $name"
        if ($choice.Current.ToggleState -ne [Windows.Automation.ToggleState]::Off) { throw "Unexpected selection of $name." }
    }
    foreach ($name in $picks) {
        (Find-Choice $name).Toggle()
        [void](Wait-Until { (Find-Choice $name).Current.ToggleState -eq [Windows.Automation.ToggleState]::On } "selection of $name")
    }
    if ((Find-Choice 'spare').Current.ToggleState -ne [Windows.Automation.ToggleState]::Off) { throw 'Spare copy was selected.' }
}

try {
    switch ($Step) {
        'select' {
            Press '^Control Room(\s*\d.*)?$'
            Press '^Clear up after finished work\s*On$'
            [void](Wait-Until {
                # WebView2 combines the two spans into the accessible list item name.
                # Check each reason on its own copy, even if a space separates them.
                $kept = @(Find-Controls ([Windows.Automation.ControlType]::ListItem) | ForEach-Object { $_.Current.Name })
                ($kept -match '^dirty\s*It holds changes that were never committed\.
            } 'reasons for keeping dirty and private')
            Select-Fixture
        }
        'reject' {
            Press '^Delete the chosen(\u2026|\.\.\.)$'
            [void](Wait-Until { Find-Text 'The selection changed. Look again and choose the current items.' } 'stale selection refusal')
        }
        'request' {
            Press '^Look again$'
            [void](Wait-Until { !(Find-Text 'The selection changed. Look again and choose the current items.') } 'refresh')
            Select-Fixture
            Press '^Delete the chosen(\u2026|\.\.\.)$'
            [void](Wait-Until { Find-Text 'The card is in the chat. Nothing is deleted before you approve it.' } 'posted request')
            Press '^Done$'
            Press '^Close the Control Room$'
        }
        'approve' {
            # Node has checked the saved action, conversation, Git refs and late edits.
            # Only act on that exact visible inbox row, never on an arbitrary Approve button.
            if ($env:CLEANUP_REQUEST -cnotmatch '^\[HUMAN_ONLY\] Clear up after finished work: .+ \(once, ask [a-f0-9]{12}\)$') {
                throw 'Missing expected cleanup question.'
            }
            Press '^Waiting for you\s*1$'
            $row = Wait-Until {
                foreach ($item in (Find-Controls ([Windows.Automation.ControlType]::ListItem))) {
                    if ($item.Current.Name -match '^Request from .+ in Cleanup trial$' -and (Find-Text $env:CLEANUP_REQUEST $item)) {
                        return $item
                    }
                }
            } 'the exact pending request in Cleanup trial'
            Press '^Approve$' $row
        }
    }
    Write-Output "Verified cleanup UI stage $Step"
} catch {
    # This window has only synthetic entries. Never print request bodies or paths.
    try {
        foreach ($item in ((Get-Root).FindAll($descendants, [Windows.Automation.Condition]::TrueCondition))) {
            $label = $item.Current.Name
            if ($label -match '^(Clear up|Control Room|Delete the chosen|Look again|[0-9]+ selected|The selection|The card|Waiting for you|Request from|Approve|Done|Close the Control|It holds|A generated|dirty|private|clean|late|spare|consilium/night-)') {
                Write-Host $item.Current.ControlType.ProgrammaticName ($label -replace '(?i)[a-z]:\\.*$', '<fixture>')
            }
        }
    } catch {}
    throw
}
) -and
                ($kept -match '^private\s*A generated folder contains possible private data or repository history\. Review it before clearing this copy\.
            } 'reasons for keeping dirty and private')
            Select-Fixture
        }
        'reject' {
            Press '^Delete the chosen(\u2026|\.\.\.)$'
            [void](Wait-Until { Find-Text 'The selection changed. Look again and choose the current items.' } 'stale selection refusal')
        }
        'request' {
            Press '^Look again$'
            [void](Wait-Until { !(Find-Text 'The selection changed. Look again and choose the current items.') } 'refresh')
            Select-Fixture
            Press '^Delete the chosen(\u2026|\.\.\.)$'
            [void](Wait-Until { Find-Text 'The card is in the chat. Nothing is deleted before you approve it.' } 'posted request')
            Press '^Done$'
            Press '^Close the Control Room$'
        }
        'approve' {
            # Node has checked the saved action, conversation, Git refs and late edits.
            # Only act on that exact visible inbox row, never on an arbitrary Approve button.
            if ($env:CLEANUP_REQUEST -cnotmatch '^\[HUMAN_ONLY\] Clear up after finished work: .+ \(once, ask [a-f0-9]{12}\)$') {
                throw 'Missing expected cleanup question.'
            }
            Press '^Waiting for you\s*1$'
            $row = Wait-Until {
                foreach ($item in (Find-Controls ([Windows.Automation.ControlType]::ListItem))) {
                    if ($item.Current.Name -match '^Request from .+ in Cleanup trial$' -and (Find-Text $env:CLEANUP_REQUEST $item)) {
                        return $item
                    }
                }
            } 'the exact pending request in Cleanup trial'
            Press '^Approve$' $row
        }
    }
    Write-Output "Verified cleanup UI stage $Step"
} catch {
    # This window has only synthetic entries. Never print request bodies or paths.
    try {
        foreach ($item in ((Get-Root).FindAll($descendants, [Windows.Automation.Condition]::TrueCondition))) {
            $label = $item.Current.Name
            if ($label -match '^(Clear up|Control Room|Delete the chosen|Look again|[0-9]+ selected|The selection|The card|Waiting for you|Request from|Approve|Done|Close the Control|It holds|A generated|dirty|private|clean|late|spare|consilium/night-)') {
                Write-Host $item.Current.ControlType.ProgrammaticName ($label -replace '(?i)[a-z]:\\.*$', '<fixture>')
            }
        }
    } catch {}
    throw
}
)
            } 'reasons for keeping dirty and private')
            Select-Fixture
        }
        'reject' {
            Press '^Delete the chosen(\u2026|\.\.\.)$'
            [void](Wait-Until { Find-Text 'The selection changed. Look again and choose the current items.' } 'stale selection refusal')
        }
        'request' {
            Press '^Look again$'
            [void](Wait-Until { !(Find-Text 'The selection changed. Look again and choose the current items.') } 'refresh')
            Select-Fixture
            Press '^Delete the chosen(\u2026|\.\.\.)$'
            [void](Wait-Until { Find-Text 'The card is in the chat. Nothing is deleted before you approve it.' } 'posted request')
            Press '^Done$'
            Press '^Close the Control Room$'
        }
        'approve' {
            # Node has checked the saved action, conversation, Git refs and late edits.
            # Only act on that exact visible inbox row, never on an arbitrary Approve button.
            if ($env:CLEANUP_REQUEST -cnotmatch '^\[HUMAN_ONLY\] Clear up after finished work: .+ \(once, ask [a-f0-9]{12}\)$') {
                throw 'Missing expected cleanup question.'
            }
            Press '^Waiting for you\s*1$'
            $row = Wait-Until {
                foreach ($item in (Find-Controls ([Windows.Automation.ControlType]::ListItem))) {
                    if ($item.Current.Name -match '^Request from .+ in Cleanup trial$' -and (Find-Text $env:CLEANUP_REQUEST $item)) {
                        return $item
                    }
                }
            } 'the exact pending request in Cleanup trial'
            Press '^Approve$' $row
        }
    }
    Write-Output "Verified cleanup UI stage $Step"
} catch {
    # This window has only synthetic entries. Never print request bodies or paths.
    try {
        foreach ($item in ((Get-Root).FindAll($descendants, [Windows.Automation.Condition]::TrueCondition))) {
            $label = $item.Current.Name
            if ($label -match '^(Clear up|Control Room|Delete the chosen|Look again|[0-9]+ selected|The selection|The card|Waiting for you|Request from|Approve|Done|Close the Control|It holds|A generated|dirty|private|clean|late|spare|consilium/night-)') {
                Write-Host $item.Current.ControlType.ProgrammaticName ($label -replace '(?i)[a-z]:\\.*$', '<fixture>')
            }
        }
    } catch {}
    throw
}
