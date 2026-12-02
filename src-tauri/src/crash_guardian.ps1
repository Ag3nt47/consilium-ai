$ErrorActionPreference = 'Stop'
$watchdogDir = [IO.Path]::Combine($data, 'watchdog')
$logPath = [IO.Path]::Combine($watchdogDir, 'crash.log')
$coveragePath = [IO.Path]::Combine($watchdogDir, ("crash-{0}-{1}.coverage.json" -f $oldPid, $oldStartedTicks))
$budgetPath = [IO.Path]::Combine($watchdogDir, 'crash-restarts.json')
$profilePin = $null
$watched = $null
$exitLock = $null
$handoffLock = $null

function Write-CrashLog([string]$message) {
    try {
        [IO.File]::AppendAllText($logPath, ("{0} crash guardian: {1}" -f [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds(), $message) + [Environment]::NewLine)
    } catch { Write-Error $_ -ErrorAction Continue }
}

try {
Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;
public static class ConsiliumCrashNative {
    [StructLayout(LayoutKind.Sequential)] struct FileIdInfo { public ulong Volume; [MarshalAs(UnmanagedType.ByValArray, SizeConst=16)] public byte[] Id; }
    [StructLayout(LayoutKind.Sequential)] struct FileInfo { public uint Attributes; public System.Runtime.InteropServices.ComTypes.FILETIME Creation, Access, Write; public uint Volume, SizeHigh, SizeLow, Links, IndexHigh, IndexLow; }
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern SafeFileHandle CreateFileW(string p,uint a,uint s,IntPtr x,uint c,uint f,IntPtr t);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool GetFileInformationByHandleEx(SafeFileHandle h,int k,out FileIdInfo i,uint n);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool GetFileInformationByHandle(SafeFileHandle h,out FileInfo i);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern uint GetFinalPathNameByHandleW(SafeFileHandle h,StringBuilder b,uint n,uint f);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern IntPtr OpenMutexW(uint a,bool i,string n);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int n);
    [DllImport("wtsapi32.dll", SetLastError=true)] static extern bool WTSQuerySessionInformationW(IntPtr s,int id,int kind,out IntPtr p,out int n);
    [DllImport("wtsapi32.dll")] static extern void WTSFreeMemory(IntPtr p);
    static string Key(SafeFileHandle h) {
        FileIdInfo i;
        if(GetFileInformationByHandleEx(h,18,out i,24)) {
            string id=BitConverter.ToString(i.Id).Replace("-","").ToLowerInvariant();
            if(id != new string('0',32)) return "Global\\Consilium.Profile.v1.id128."+i.Volume.ToString("x16")+"."+id+".mutex";
        } else { int e=Marshal.GetLastWin32Error(); if(e!=87 && e!=50) throw new Win32Exception(e); }
        FileInfo c; if(!GetFileInformationByHandle(h,out c)) throw new Win32Exception(Marshal.GetLastWin32Error());
        ulong index=((ulong)c.IndexHigh<<32)|c.IndexLow;
        if(index==0) throw new InvalidOperationException("Profile has no stable directory identity.");
        return "Global\\Consilium.Profile.v1.id64."+c.Volume.ToString("x8")+"."+index.ToString("x16")+".mutex";
    }
    public static SafeFileHandle PinProfile(string path,string key) {
        var h=CreateFileW(path,0,3,IntPtr.Zero,3,0x02000000,IntPtr.Zero);
        if(h.IsInvalid) throw new Win32Exception(Marshal.GetLastWin32Error());
        try { if(Key(h)!=key) throw new InvalidOperationException("Profile identity changed."); return h; } catch {h.Dispose();throw;}
    }
    public static string ProfileKey(string path) {
        using(var h=CreateFileW(path,0,3,IntPtr.Zero,3,0x02000000,IntPtr.Zero)) {
            if(h.IsInvalid) throw new Win32Exception(Marshal.GetLastWin32Error()); return Key(h);
        }
    }
    public static string CanonicalFile(string path) {
        using(var h=CreateFileW(path,0,7,IntPtr.Zero,3,0,IntPtr.Zero)) {
            if(h.IsInvalid) throw new Win32Exception(Marshal.GetLastWin32Error());
            var b=new StringBuilder(32768); uint n=GetFinalPathNameByHandleW(h,b,(uint)b.Capacity,0);
            if(n==0 || n>=b.Capacity) throw new Win32Exception(Marshal.GetLastWin32Error()); return b.ToString();
        }
    }
    public static bool HasOwner(string name) {
        IntPtr h=OpenMutexW(0x00100000,false,name);
        if(h==IntPtr.Zero) {int e=Marshal.GetLastWin32Error();if(e==2)return false;throw new Win32Exception(e);}
        try{return true;}finally{CloseHandle(h);} // Never retain this lifetime-only admission handle across launch.
    }
    public static bool SessionEnding() {
        if(GetSystemMetrics(0x2000)!=0) return true;
        IntPtr p; int n;
        if(!WTSQuerySessionInformationW(IntPtr.Zero,Process.GetCurrentProcess().SessionId,8,out p,out n))
            throw new Win32Exception(Marshal.GetLastWin32Error());
        try {if(n<4)throw new InvalidOperationException("Session state is unavailable.");int state=Marshal.ReadInt32(p);return state<0 || state>5;}
        finally{WTSFreeMemory(p);}
    }
}
'@

function Get-CrashBlock {
    if ([ConsiliumCrashNative]::SessionEnding()) { return 'session ending' }
    if (Test-Path -LiteralPath ([IO.Path]::Combine($data, 'update\installing.lock'))) { return 'update in progress' }
    if (Test-Path -LiteralPath ([IO.Path]::Combine($data, 'deliberate_quit.flag'))) { return 'deliberate quit' }
    if ([ConsiliumCrashNative]::HasOwner($profileMutex)) { return 'profile already has a GUI owner' }
    return $null
}

function Take-ExitLocks {
    # These overlap Rust ExitClaim and the existing detached update/restart helper.
    $script:exitLock = [IO.File]::Open(([IO.Path]::Combine($watchdogDir, 'exit.lock')), 'OpenOrCreate', 'ReadWrite', 'ReadWrite')
    $script:exitLock.Lock(0, 1)
    $script:handoffLock = [IO.File]::Open(([IO.Path]::Combine($watchdogDir, 'detached-exit.lock')), 'OpenOrCreate', 'ReadWrite', 'ReadWrite')
    $script:handoffLock.Lock(0, 1)
}

function Release-ExitLocks {
    if ($null -ne $script:handoffLock) { $script:handoffLock.Dispose(); $script:handoffLock = $null }
    if ($null -ne $script:exitLock) { $script:exitLock.Dispose(); $script:exitLock = $null }
}

function Reserve-CrashAttempt {
    $now = [DateTimeOffset]::UtcNow.ToUnixTimeMilliseconds()
    $attempts = @()
    if (Test-Path -LiteralPath $budgetPath) {
        $item = Get-Item -LiteralPath $budgetPath -Force
        if ($item.Length -gt 32768 -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'invalid crash retry ledger' }
        $saved = [IO.File]::ReadAllText($budgetPath) | ConvertFrom-Json
        if ($saved.schema -ne 1 -or $saved.attempts -isnot [array] -or @($saved.attempts).Count -gt 3) { throw 'invalid crash retry ledger' }
        foreach ($stamp in @($saved.attempts)) {
            if (($stamp -isnot [long] -and $stamp -isnot [int]) -or $stamp -lt 0) { throw 'invalid crash retry timestamp' }
            if ($stamp -gt $now) { throw 'clock moved behind the last crash retry' }
            if ($now - $stamp -lt 600000) { $attempts += [long]$stamp }
        }
    }
    if ($attempts.Count -ge 3) { throw 'crash retry limit reached (3 attempts in 10 minutes)' }
    $attempts += $now
    $temporary = $budgetPath + '.' + [Guid]::NewGuid().ToString('N') + '.tmp'
    try {
        $raw = @{schema=1;attempts=@($attempts)} | ConvertTo-Json -Compress
        [IO.File]::WriteAllText($temporary, $raw, [Text.UTF8Encoding]::new($false))
        if (Test-Path -LiteralPath $budgetPath) { [IO.File]::Replace($temporary, $budgetPath, [NullString]::Value) }
        else { [IO.File]::Move($temporary, $budgetPath) }
    } finally { if (Test-Path -LiteralPath $temporary) { Remove-Item -LiteralPath $temporary } }
    return @(2, 5, 15)[$attempts.Count - 1]
}

function Has-ReplacementCoverage($process) {
    $path = [IO.Path]::Combine($watchdogDir, ("crash-{0}-{1}.coverage.json" -f $process.Id, $process.StartTime.ToUniversalTime().Ticks))
    if (-not (Test-Path -LiteralPath $path)) { return $false }
    $item = Get-Item -LiteralPath $path -Force
    if ($item.Length -gt 2048 -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) { throw 'invalid crash recovery handoff' }
    $state = [IO.File]::ReadAllText($path) | ConvertFrom-Json
    if ($state.watched_pid -ne $process.Id -or $state.watched_ticks -ne $process.StartTime.ToUniversalTime().Ticks) { throw 'crash recovery handoff identity differs' }
    $guardian = $null
    try {
        $guardian = Get-Process -Id $state.helper_pid -ErrorAction SilentlyContinue
        if ($null -eq $guardian) { return $false }
        $null = $guardian.Handle
        return -not $guardian.HasExited -and $guardian.StartTime.ToUniversalTime().Ticks -eq $state.helper_ticks
    } finally { if ($null -ne $guardian) { $guardian.Dispose() } }
}

    $profilePin = [ConsiliumCrashNative]::PinProfile($data, $profileMutex)
    if ((Get-Item -LiteralPath $watchdogDir -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'indirect crash recovery directory' }
    $watched = Get-Process -Id $oldPid
    $null = $watched.Handle
    if ($watched.SessionId -ne [Diagnostics.Process]::GetCurrentProcess().SessionId) { throw 'guardian is outside the GUI session' }
    if ($watched.StartTime.ToUniversalTime().Ticks -ne $oldStartedTicks -or
        -not [String]::Equals([ConsiliumCrashNative]::CanonicalFile($watched.Path), [ConsiliumCrashNative]::CanonicalFile($target), [StringComparison]::OrdinalIgnoreCase)) {
        throw 'original GUI process identity changed'
    }
    $readyTemporary = $readyPath + '.tmp'
    try {
        [IO.File]::WriteAllText($readyTemporary, [string]$PID)
        [IO.File]::Move($readyTemporary, $readyPath)
    } finally { if (Test-Path -LiteralPath $readyTemporary) { Remove-Item -LiteralPath $readyTemporary } }
    $waiting = [Diagnostics.Stopwatch]::StartNew()
    while (-not (Test-Path -LiteralPath $armPath)) {
        if ($waiting.Elapsed.TotalSeconds -ge 30) { throw 'crash recovery was not armed' }
        Start-Sleep -Milliseconds 50
    }
    $self = Get-Process -Id $PID
    try {
        $coverage = @{watched_pid=$oldPid;watched_ticks=$oldStartedTicks;helper_pid=$PID;helper_ticks=$self.StartTime.ToUniversalTime().Ticks}
        $coverageTemporary = $coveragePath + '.' + [Guid]::NewGuid().ToString('N') + '.tmp'
        try {
            [IO.File]::WriteAllText($coverageTemporary, ($coverage | ConvertTo-Json -Compress))
            [IO.File]::Move($coverageTemporary, $coveragePath)
        } finally { if (Test-Path -LiteralPath $coverageTemporary) { Remove-Item -LiteralPath $coverageTemporary } }
    } finally { $self.Dispose() }
    Write-CrashLog "armed for process $oldPid"
    $replacement = $false
    while ($true) {
        while (-not $watched.WaitForExit(250)) {
            if ($replacement -and (Has-ReplacementCoverage $watched)) {
                Write-CrashLog "replacement $($watched.Id) has its own armed guardian"
                return
            }
        }
        if ($replacement -and (Has-ReplacementCoverage $watched)) {
            Write-CrashLog "replacement $($watched.Id) already transferred recovery"
            return
        }
        $code = $watched.ExitCode
        Write-CrashLog "process $($watched.Id) exited with code $code"
        if ($null -eq $code) { throw 'original process exit code is unavailable' }
        # Normal close, managed app.exit(0), and Windows session termination stay closed.
        if ($code -eq 0 -or $code -eq -1073741510) { return }
        $block = Get-CrashBlock
        if ($block) { Write-CrashLog "suppressed ($block)"; return }
        try { Take-ExitLocks } catch { Write-CrashLog 'suppressed (another update or restart owns exit coordination)'; return }
        try {
            $block = Get-CrashBlock
            if ($block) { Write-CrashLog "suppressed before retry ($block)"; return }
            $delay = Reserve-CrashAttempt
            Write-CrashLog "abnormal exit; retry reserved after $delay seconds"
            $backoff = [Diagnostics.Stopwatch]::StartNew()
            while ($backoff.Elapsed.TotalSeconds -lt $delay) {
                $block = Get-CrashBlock
                if ($block) { Write-CrashLog "suppressed during retry ($block)"; return }
                Start-Sleep -Milliseconds 100
            }
            $block = Get-CrashBlock
            if ($block) { Write-CrashLog "suppressed before launch ($block)"; return }
            $env:CONSILIUM_DATA = $data
            $next = Start-Process -FilePath $target -WorkingDirectory ([IO.Path]::GetDirectoryName($target)) -WindowStyle Normal -PassThru
            $null = $next.Handle
            Write-CrashLog "started replacement process $($next.Id)"
        } finally { Release-ExitLocks }
        $watched.Dispose()
        $watched = $next
        $replacement = $true
        # Keep watching early replacement failures until its own guardian proves admission.
    }
} catch {
    try { Write-CrashLog ("stopped: " + $_.Exception.Message) } catch { Write-Error $_ -ErrorAction Continue }
    exit 1
} finally {
    Release-ExitLocks
    if ($null -ne $watched) { $watched.Dispose() }
    if ($null -ne $profilePin) { $profilePin.Dispose() }
    Remove-Item -LiteralPath $readyPath, $armPath, $coveragePath, $PSCommandPath -ErrorAction SilentlyContinue
}
