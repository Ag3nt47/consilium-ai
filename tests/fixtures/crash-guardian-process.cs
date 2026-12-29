// Disposable process for the native crash-guardian tests. Never runs Consilium or user commands.
using System;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;

class CrashGuardianProcess {
    [StructLayout(LayoutKind.Sequential)] struct Limits {
        public long ProcessTime, JobTime;
        public uint Flags;
        public UIntPtr MinWorkingSet, MaxWorkingSet;
        public uint ActiveProcesses;
        public UIntPtr Affinity;
        public uint Priority, Scheduling;
    }
    [StructLayout(LayoutKind.Sequential)] struct Counters {
        public ulong Reads, Writes, Other, ReadBytes, WriteBytes, OtherBytes;
    }
    [StructLayout(LayoutKind.Sequential)] struct ExtendedLimits {
        public Limits Basic;
        public Counters Io;
        public UIntPtr ProcessMemory, JobMemory, PeakProcessMemory, PeakJobMemory;
    }
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)] static extern IntPtr CreateJobObjectW(IntPtr a,string n);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool SetInformationJobObject(IntPtr j,int k,ref ExtendedLimits i,uint n);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool AssignProcessToJobObject(IntPtr j,IntPtr p);
    [DllImport("kernel32.dll", SetLastError=true)] static extern bool IsProcessInJob(IntPtr p,IntPtr j,out bool inside);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);

    static int JobHost(string launcher,string ready,string receipt) {
        IntPtr job=CreateJobObjectW(IntPtr.Zero,null);
        if(job==IntPtr.Zero) return 81;
        var limits=new ExtendedLimits(); limits.Basic.Flags=0x2000; // KILL_ON_JOB_CLOSE
        if(!SetInformationJobObject(job,9,ref limits,(uint)Marshal.SizeOf(limits)) ||
           !AssignProcessToJobObject(job,Process.GetCurrentProcess().Handle)) return 82;
        var start=new ProcessStartInfo(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.System),"WindowsPowerShell/v1.0/powershell.exe"),
            "-NoProfile -NonInteractive -ExecutionPolicy Bypass -File \""+launcher+"\"");
        start.UseShellExecute=false;start.CreateNoWindow=true;
        using(var child=Process.Start(start)) { if(!child.WaitForExit(30000) || child.ExitCode!=0) return 83; }
        var timer=Stopwatch.StartNew();
        while(!File.Exists(ready) && timer.Elapsed.TotalSeconds<15) Thread.Sleep(50);
        if(!File.Exists(ready)) return 84;
        using(var helper=Process.GetProcessById(int.Parse(File.ReadAllText(ready)))) {
            bool inside;
            if(!IsProcessInJob(helper.Handle,job,out inside)) return 85;
            File.WriteAllText(receipt,inside ? "inside" : "outside");
        }
        CloseHandle(job); // The host dies with its job; the WMI-owned guardian must survive.
        return 0;
    }

    // The driver may still have a file open when it is first seen. An unhandled sharing error
    // here would be an abnormal exit, which the guardian rightly answers with another restart.
    static T WhenFree<T>(Func<T> use) {
        var timer=Stopwatch.StartNew();
        while(true) {
            try { return use(); }
            catch(IOException) { if(timer.Elapsed.TotalSeconds>=5) throw; }
            Thread.Sleep(10);
        }
    }

    static int Main(string[] args) {
        if(args.Length==4 && args[0]=="jobhost") return JobHost(args[1],args[2],args[3]);
        string profile=Environment.GetEnvironmentVariable("CONSILIUM_DATA");
        if(String.IsNullOrEmpty(profile) || !Directory.Exists(profile)) return 90;
        string mutex=File.ReadAllText(Path.Combine(profile,"fixture.mutex"));
        using(var owner=new Mutex(false,mutex)) {
            if(args.Length==2 && args[0]=="watch") {
                File.WriteAllText(Path.Combine(profile,"fixture-original.ready"),Process.GetCurrentProcess().Id.ToString());
                while(!File.Exists(Path.Combine(profile,"fixture-original.stop"))) Thread.Sleep(25);
                return int.Parse(args[1]);
            }
            string started=Process.GetCurrentProcess().Id+"|"+profile+"|"+Process.GetCurrentProcess().SessionId+Environment.NewLine;
            WhenFree(() => { File.AppendAllText(Path.Combine(profile,"fixture-starts.log"),started); return true; });
            if(File.ReadAllText(Path.Combine(profile,"fixture.mode"))=="crash") return 17;
            while(!File.Exists(Path.Combine(profile,"fixture-replacement.stop"))) Thread.Sleep(25);
            int requested;
            if(Int32.TryParse(WhenFree(() => File.ReadAllText(Path.Combine(profile,"fixture-replacement.stop"))),out requested)) return requested;
        }
        return 0;
    }
}
