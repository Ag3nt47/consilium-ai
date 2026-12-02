using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Threading;

public sealed class ConsiliumAudioSessionSample
{
    public long ObservedAtUnixMs { get; set; }
    public uint ProcessId { get; set; }
    public int State { get; set; }
    public float Peak { get; set; }
}

public static class ConsiliumAudioSessionTracker
{
    private const int AudioSessionStateActive = 1;
    private const int ERender = 0;
    private const int EMultimedia = 1;
    private const uint ClsCtxAll = 23;

    private static readonly object Gate = new object();
    private static readonly List<ConsiliumAudioSessionSample> Samples = new List<ConsiliumAudioSessionSample>();
    private static Thread worker;
    private static volatile bool running;
    private static string failure;
    private static string monitoredEndpointId;

    public static string Failure
    {
        get { lock (Gate) return failure; }
    }

    public static string MonitoredEndpointId
    {
        get { lock (Gate) return monitoredEndpointId; }
    }

    public static void Start()
    {
        lock (Gate)
        {
            if (worker != null) throw new InvalidOperationException("The Windows audio-session tracker is already running.");
            Samples.Clear();
            failure = null;
            monitoredEndpointId = null;
            running = true;
            worker = new Thread(Run) { IsBackground = true, Name = "Consilium audio-session tracker" };
            worker.SetApartmentState(ApartmentState.MTA);
            worker.Start();
        }
    }

    public static ConsiliumAudioSessionSample[] Stop()
    {
        Thread thread;
        lock (Gate)
        {
            running = false;
            thread = worker;
        }
        if (thread != null && !thread.Join(TimeSpan.FromSeconds(5)))
        {
            throw new TimeoutException("The Windows audio-session tracker did not stop.");
        }
        lock (Gate)
        {
            worker = null;
            return Samples.ToArray();
        }
    }

    private static void Run()
    {
        object deviceEnumeratorObject = null;
        IConsiliumMMDevice endpoint = null;
        object managerObject = null;
        try
        {
            deviceEnumeratorObject = new ConsiliumMMDeviceEnumeratorComObject();
            var deviceEnumerator = (IConsiliumMMDeviceEnumerator)deviceEnumeratorObject;
            Marshal.ThrowExceptionForHR(deviceEnumerator.GetDefaultAudioEndpoint(ERender, EMultimedia, out endpoint));
            IntPtr endpointIdPointer = IntPtr.Zero;
            try
            {
                Marshal.ThrowExceptionForHR(endpoint.GetId(out endpointIdPointer));
                var endpointId = Marshal.PtrToStringUni(endpointIdPointer);
                lock (Gate) monitoredEndpointId = endpointId;
            }
            finally
            {
                if (endpointIdPointer != IntPtr.Zero) Marshal.FreeCoTaskMem(endpointIdPointer);
            }

            var managerId = typeof(IConsiliumAudioSessionManager2).GUID;
            Marshal.ThrowExceptionForHR(endpoint.Activate(ref managerId, ClsCtxAll, IntPtr.Zero, out managerObject));
            var manager = (IConsiliumAudioSessionManager2)managerObject;

            while (running)
            {
                Sample(manager);
                Thread.Sleep(25);
            }
        }
        catch (Exception error)
        {
            lock (Gate) failure = error.GetType().Name + ": " + error.Message;
        }
        finally
        {
            Release(managerObject);
            Release(endpoint);
            Release(deviceEnumeratorObject);
        }
    }

    private static void Sample(IConsiliumAudioSessionManager2 manager)
    {
        IConsiliumAudioSessionEnumerator sessions = null;
        try
        {
            Marshal.ThrowExceptionForHR(manager.GetSessionEnumerator(out sessions));
            int count;
            Marshal.ThrowExceptionForHR(sessions.GetCount(out count));
            var observedAt = DateTimeOffset.UtcNow.ToUnixTimeMilliseconds();
            for (var index = 0; index < count; index++)
            {
                IConsiliumAudioSessionControl control = null;
                try
                {
                    if (sessions.GetSession(index, out control) < 0 || control == null) continue;
                    var control2 = (IConsiliumAudioSessionControl2)control;
                    uint processId;
                    int state;
                    if (control2.GetProcessId(out processId) < 0 || control.GetState(out state) < 0) continue;

                    var peak = 0.0f;
                    var meter = control as IConsiliumAudioMeterInformation;
                    if (meter != null) meter.GetPeakValue(out peak);
                    if (state != AudioSessionStateActive && peak <= 0.0001f) continue;

                    lock (Gate)
                    {
                        Samples.Add(new ConsiliumAudioSessionSample {
                            ObservedAtUnixMs = observedAt,
                            ProcessId = processId,
                            State = state,
                            Peak = peak,
                        });
                    }
                }
                catch (COMException)
                {
                    // Sessions can disappear between enumeration and inspection.
                }
                catch (InvalidCastException)
                {
                    // System-owned sessions do not always expose the per-process control interface.
                }
                finally
                {
                    Release(control);
                }
            }
        }
        finally
        {
            Release(sessions);
        }
    }

    private static void Release(object value)
    {
        if (value != null && Marshal.IsComObject(value)) Marshal.FinalReleaseComObject(value);
    }
}

[ComImport]
[Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")]
internal class ConsiliumMMDeviceEnumeratorComObject { }

[ComImport]
[Guid("A95664D2-9614-4F35-A746-DE8DB63617E6")]
[InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
internal interface IConsiliumMMDeviceEnumerator
{
    [PreserveSig] int EnumAudioEndpoints(int dataFlow, uint stateMask, out IntPtr devices);
    [PreserveSig] int GetDefaultAudioEndpoint(int dataFlow, int role, out IConsiliumMMDevice endpoint);
    [PreserveSig] int GetDevice(IntPtr id, out IConsiliumMMDevice device);
    [PreserveSig] int RegisterEndpointNotificationCallback(IntPtr client);
    [PreserveSig] int UnregisterEndpointNotificationCallback(IntPtr client);
}

[ComImport]
[Guid("D666063F-1587-4E43-81F1-B948E807363F")]
[InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
internal interface IConsiliumMMDevice
{
    [PreserveSig] int Activate(ref Guid interfaceId, uint classContext, IntPtr activationParameters,
        [MarshalAs(UnmanagedType.IUnknown)] out object instance);
    [PreserveSig] int OpenPropertyStore(uint access, out IntPtr properties);
    [PreserveSig] int GetId(out IntPtr id);
    [PreserveSig] int GetState(out uint state);
}

[ComImport]
[Guid("77AA99A0-1BD6-484F-8BC7-2C654C9A9B6F")]
[InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
internal interface IConsiliumAudioSessionManager2
{
    [PreserveSig] int GetAudioSessionControl(ref Guid sessionId, uint streamFlags, out IntPtr control);
    [PreserveSig] int GetSimpleAudioVolume(ref Guid sessionId, uint streamFlags, out IntPtr volume);
    [PreserveSig] int GetSessionEnumerator(out IConsiliumAudioSessionEnumerator sessions);
    [PreserveSig] int RegisterSessionNotification(IntPtr notification);
    [PreserveSig] int UnregisterSessionNotification(IntPtr notification);
    [PreserveSig] int RegisterDuckNotification(IntPtr sessionId, IntPtr notification);
    [PreserveSig] int UnregisterDuckNotification(IntPtr notification);
}

[ComImport]
[Guid("E2F5BB11-0570-40CA-ACDD-3AA01277DEE8")]
[InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
internal interface IConsiliumAudioSessionEnumerator
{
    [PreserveSig] int GetCount(out int count);
    [PreserveSig] int GetSession(int index, out IConsiliumAudioSessionControl control);
}

[ComImport]
[Guid("F4B1A599-7266-4319-A8CA-E70ACB11E8CD")]
[InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
internal interface IConsiliumAudioSessionControl
{
    [PreserveSig] int GetState(out int state);
    [PreserveSig] int GetDisplayName(out IntPtr name);
    [PreserveSig] int SetDisplayName(IntPtr name, ref Guid eventContext);
    [PreserveSig] int GetIconPath(out IntPtr path);
    [PreserveSig] int SetIconPath(IntPtr path, ref Guid eventContext);
    [PreserveSig] int GetGroupingParam(out Guid grouping);
    [PreserveSig] int SetGroupingParam(ref Guid grouping, ref Guid eventContext);
    [PreserveSig] int RegisterAudioSessionNotification(IntPtr notification);
    [PreserveSig] int UnregisterAudioSessionNotification(IntPtr notification);
}

[ComImport]
[Guid("BFB7FF88-7239-4FC9-8FA2-07C950BE9C6D")]
[InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
internal interface IConsiliumAudioSessionControl2
{
    [PreserveSig] int GetState(out int state);
    [PreserveSig] int GetDisplayName(out IntPtr name);
    [PreserveSig] int SetDisplayName(IntPtr name, ref Guid eventContext);
    [PreserveSig] int GetIconPath(out IntPtr path);
    [PreserveSig] int SetIconPath(IntPtr path, ref Guid eventContext);
    [PreserveSig] int GetGroupingParam(out Guid grouping);
    [PreserveSig] int SetGroupingParam(ref Guid grouping, ref Guid eventContext);
    [PreserveSig] int RegisterAudioSessionNotification(IntPtr notification);
    [PreserveSig] int UnregisterAudioSessionNotification(IntPtr notification);
    [PreserveSig] int GetSessionIdentifier(out IntPtr identifier);
    [PreserveSig] int GetSessionInstanceIdentifier(out IntPtr identifier);
    [PreserveSig] int GetProcessId(out uint processId);
    [PreserveSig] int IsSystemSoundsSession();
    [PreserveSig] int SetDuckingPreference([MarshalAs(UnmanagedType.Bool)] bool optOut);
}

[ComImport]
[Guid("C02216F6-8C67-4B5B-9D00-D008E73E0064")]
[InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
internal interface IConsiliumAudioMeterInformation
{
    [PreserveSig] int GetPeakValue(out float peak);
    [PreserveSig] int GetMeteringChannelCount(out uint count);
    [PreserveSig] int GetChannelsPeakValues(uint count, [Out] float[] peaks);
    [PreserveSig] int QueryHardwareSupport(out uint mask);
}
