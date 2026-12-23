# SPDX-License-Identifier: LicenseRef-watching-zenoh-NonCommercial-1.0 OR LicenseRef-watching-zenoh-Commercial
# SPDX-FileCopyrightText: Copyright (c) 2026 newmassrael
<#
The pico ABI performance matrix on Windows x64 and x86 (docs/pico-perf-matrix.md section 6): the runner of
scripts/host-bench/perf_matrix.py for a host it cannot run on (no taskset, no /proc, no SIGTERM, no
Python of the tree's floor). The gate stays perf_matrix.py's: this writes a reading of the shape
'perf_matrix.py run' writes, its record's platform the plan's (windows-x64 or windows-x86, by the width of
the package), which 'perf_matrix.py --gate' judges against that platform's table
(deploy/pico_perf_ceiling_windows.json, deploy/pico_perf_ceiling_windows_x86.json).

  perf_matrix.ps1 -Mode all -Plan plan.json -PicoSource DIR|ZIP -Package ZIP -UdpPackage ZIP -Probe perf_probe.c -Work DIR
                  [-BasePackage ZIP -BaseUdpPackage ZIP]
                  [-ClientCpus 4-7] [-ServerCpus 8-11] [-Reps 3] [-Sizes 8,64,1024] [-Transports tcp,udp,multicast]
                  [-Batching off,on] [-Workloads rtt,thr] [-Pings 20000] [-GroupInterface {GUID}] [-Sequential]
  perf_matrix.ps1 -Mode count -Plan plan.json -Work DIR [-Xperf PATH] [-Sizes 8] [-Transports multicast] [-Batching off]
                  [-Workloads thr] [-ClientCpus 4-7] [-ServerCpus 8-11] [-Pings 2000] [-WindowS 2]
  perf_matrix.ps1 -Mode idle-cpus [-IdleSeconds 10] [-PerSide 4]

Modes: build (arm P and the probe against each arm, into -Work), run (the matrix over what build left
in -Work), all (both), count (one cell an arm of the selection over what build left, each traced by xperf
from an elevated shell, see below), idle-cpus (each CPU's busy share and a pinning of two sides of whole
cores, the least busy first, printed as the words -ClientCpus and -ServerCpus take).

The plan ('perf_matrix.py windows-plan PACKAGE UDP_PACKAGE OUT [BASE BASE_UDP]', made from the packages
in a checkout of their commit or on the machine that built them) names arm W's package by its digest, arm P's switches, the arms, the figures and the rules of a
cell (the foreign-use limit, the runs a disturbed cell is given, the settle, the tail, the readiness
bound), so nothing here restates them.

A plan made with BASE and BASE_UDP carries the package before as arm B (-BasePackage, -BaseUdpPackage, each
held to the plan's digest): arm W's build of another commit, its probe compiled from the same perf_probe.c
against its own headers, its DLLs in directories of their own (they have arm W's names). Its cells run
with arm P's and arm W's in every repetition, each repetition starting one arm later than the one before,
so a step is read against the package it follows on one host in one run. 'perf_matrix.py --gate' reports
W over B and judges none of its rows.

Arm P is zenoh-pico from -PicoSource (an export of the pinned vendor/zenoh-pico), configured by
CMake's generator of the newest Visual Studio vswhere names, on that installation (-Generator names
another, whose installation CMake picks), for the plan's platform (CMake's -A x64 or Win32, the package's
width), Release, shared, without examples and tests, with the plan's switches: the configuration
capability_cost_gate.pico_reference_tree gives it on Linux. The cache entries of pico's own options and
every switch pico built otherwise than asked are recorded. Arm W is the package's all-doors DLL.
perf_probe.c is compiled against each with MSVC, the compiler of the plan's width (vcvarsall.bat with the
plan's vcvars).

A cell runs as on Linux: the server side, then the client side, each started suspended, pinned with
SetProcessAffinityMask to -ServerCpus or -ClientCpus and resumed, so none of it runs elsewhere (taskset
on Linux); its stdout and stderr in one file; stopped by its named event where Linux sends SIGTERM, and
terminated if it has not ended 5 s later. The whole CPU of a process is GetProcessTimes of it once it
ended, and its peak working set is its own last line. A cell counts when the pinned CPUs were used by
nothing else: their busy time (kernel less idle, interrupts and DPCs, plus user; nodrop.py leaves
interrupts out on Linux alike) less the CPU of the two processes, over the CPU seconds the cell had, at
most the plan's limit; a disturbed cell is run again, and once more after the last repetition.

A throughput cell of a reference (the plan's no_drop.arms) that answered success on a reliable stream for
puts it never delivered is read, as perf_matrix.py reads it, at the highest paced rate it delivers whole
(RFC 2544's throughput; perf_probe.c -r): Invoke-NoDropSearch bisects by the plan's no_drop rules, and the
cell keeps the saturating run's loss beside the figures (no_drop). A paced run's verdict on its rate stands
only on a quiet host, as its figures do.

Multicast joins the plan's group on the adapter of the default route (-GroupInterface names another by
its GUID), since the loopback adapter of Windows carries no group. Before the matrix each arm is asked
for a short round trip on it; when neither arm forms a group, the host does not carry one to its own
members (the adapter, or a firewall that drops the datagrams), the transport is left out, and the
record says why. No firewall rule is read or changed.

-Sequential runs the matrix as a measured lane does ('perf_matrix.py --gate RESULT --measured-lane'): the pinned
CPUs are read idle for the plan's sequential.quiet_s seconds before the first cell and the busiest share recorded
(host_quiet), every run records it, and a run with -Sequential measures nothing on a host whose busiest CPU was over
the plan's foreign_limit; the repetitions of a cell are those its sequential test takes (Test-CellStops, the plan's
sequential rule, recorded as the record's sequential), up to sequential.max_reps in place of -Reps, and a cell the
host disturbed is run again within its repetition, before the cells are read for a verdict.

Every run records the host's timer resolution (NtQueryTimerResolution: the current one, the finest and the
coarsest) and its power plan as it starts, and each measured cell the resolution read while its two programs
ran, so the gate refuses a run whose arms of a row waited on different ticks.

A counted cell (-Mode count, docs/size/win-budget/win-io-structure.md W0a) runs once, untimed: the kernel's
system-call and thread events and the Winsock AFD provider's events are traced from before its programs start
to after they end (xperf -on PROC_THREAD+LOADER+SYSCALL and Microsoft-Windows-Winsock-AFD, -Xperf naming
xperf.exe where the Windows Performance Toolkit's is not found), and each program's system calls by service, its
AFD operations and the messages of its side (the subscriber's every delivery, the publisher's puts, the pong's
answers, the ping's every round trip) are one line of counts.jsonl, which 'perf_matrix.py windows-counts'
divides a message. The trace slows the cell: a count times nothing, and no figure of it is judged.

Exit status: 0 when the mode ran, 2 when an input is refused or a build failed (the log is named),
64 for a usage error.
#>
[CmdletBinding()]
param(
    [ValidateSet('all', 'build', 'run', 'count', 'idle-cpus')][string]$Mode = 'all',
    [string]$Plan = '',
    [string]$PicoSource = '',
    [string]$Package = '',
    [string]$UdpPackage = '',
    [string]$BasePackage = '',
    [string]$BaseUdpPackage = '',
    [string]$Probe = '',
    [string]$Work = '',
    [int]$Reps = 3,
    [switch]$Sequential,
    [string]$Sizes = '8,64,1024',
    [string]$Transports = 'tcp,udp,multicast',
    [string]$Batching = 'off,on',
    [string]$Workloads = 'rtt,thr',
    [string]$ClientCpus = '4-7',
    [string]$ServerCpus = '8-11',
    [int]$Pings = 20000,
    [int]$WarmupMs = 3000,
    [int]$WindowS = 5,
    [int]$TimeoutMs = 100,
    [string]$GroupInterface = '',
    [string]$CMake = '',
    [string]$Generator = '',
    [string]$Xperf = '',
    [double]$IdleSeconds = 10,
    [int]$PerSide = 4
)

$ErrorActionPreference = 'Stop'
# Windows PowerShell 5.1 writes an array that passed through a pipeline as {"value": [...], "Count": n} while
# the extended type data of System.Array is loaded; the reading is read by Python and must hold plain arrays.
Remove-TypeData System.Array -ErrorAction SilentlyContinue
[System.Threading.Thread]::CurrentThread.CurrentCulture = [System.Globalization.CultureInfo]::InvariantCulture
$Utf8 = New-Object System.Text.UTF8Encoding $false

# -- the host's own readings: processes, CPU times, topology ------------------------------------------------

if (-not ('WzPerfNative' -as [type])) {
    Add-Type -Language CSharp -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;

public class WzPerfChild {
    public IntPtr Process;
    public int Pid;
}

// What a traced program did: its system calls, by the service each entered, and the Winsock AFD provider's
// events of it, by name.
public class WzPerfCount {
    public long Syscalls;
    public Dictionary<string, long> Services = new Dictionary<string, long>();
    public Dictionary<string, long> Afd = new Dictionary<string, long>();
}

public static class WzPerfNative {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct STARTUPINFO {
        public int cb; public string lpReserved; public string lpDesktop; public string lpTitle;
        public int dwX; public int dwY; public int dwXSize; public int dwYSize;
        public int dwXCountChars; public int dwYCountChars; public int dwFillAttribute; public int dwFlags;
        public short wShowWindow; public short cbReserved2; public IntPtr lpReserved2;
        public IntPtr hStdInput; public IntPtr hStdOutput; public IntPtr hStdError;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct PROCESS_INFORMATION {
        public IntPtr hProcess; public IntPtr hThread; public int dwProcessId; public int dwThreadId;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct SECURITY_ATTRIBUTES {
        public int nLength; public IntPtr lpSecurityDescriptor; public int bInheritHandle;
    }

    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    private static extern bool CreateProcessW(string application, StringBuilder commandLine, IntPtr processAttributes,
        IntPtr threadAttributes, bool inheritHandles, uint flags, IntPtr environment, string directory,
        ref STARTUPINFO startup, out PROCESS_INFORMATION information);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    private static extern IntPtr CreateFileW(string name, uint access, uint share, ref SECURITY_ATTRIBUTES attributes,
        uint disposition, uint flags, IntPtr template);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool SetProcessAffinityMask(IntPtr process, UIntPtr mask);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern uint ResumeThread(IntPtr thread);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool TerminateProcess(IntPtr process, uint code);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool CloseHandle(IntPtr handle);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern uint WaitForSingleObject(IntPtr handle, uint milliseconds);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GetExitCodeProcess(IntPtr process, out uint code);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GetProcessTimes(IntPtr process, out long created, out long exited, out long kernel,
        out long user);
    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    private static extern IntPtr OpenEventW(uint access, bool inherit, string name);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool SetEvent(IntPtr handle);
    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GetLogicalProcessorInformation(IntPtr buffer, ref uint length);
    [DllImport("ntdll.dll")]
    private static extern int NtQuerySystemInformation(int infoClass, IntPtr buffer, int length, out int returned);
    [DllImport("ntdll.dll")]
    private static extern int NtQueryTimerResolution(out uint coarsest, out uint finest, out uint current);

    private static readonly IntPtr Invalid = new IntPtr(-1);
    private const uint GenericRead = 0x80000000, GenericWrite = 0x40000000, ShareReadWrite = 3;
    private const uint CreateAlways = 2, OpenExisting = 3, Normal = 0x80;
    private const uint CreateSuspended = 0x4, DetachedProcess = 0x8, UseStdHandles = 0x100;
    private const uint EventModifyState = 0x2;
    private const int ProcessorPerformance = 8, PerformanceRecord = 48, MaxCpus = 64;

    private static string Quote(string word) {
        if (word.Length > 0 && word.IndexOfAny(new char[] { ' ', '\t', '"' }) < 0) return word;
        return "\"" + word.Replace("\"", "\\\"") + "\"";
    }

    // The program started suspended, its affinity set to mask, then resumed: no instruction of it runs on
    // another CPU, as with taskset. Its stdout and stderr are one file.
    public static WzPerfChild Start(string program, string[] words, string directory, string output, ulong mask) {
        StringBuilder line = new StringBuilder(Quote(program));
        foreach (string word in words) { line.Append(' '); line.Append(Quote(word)); }
        SECURITY_ATTRIBUTES inherit = new SECURITY_ATTRIBUTES();
        inherit.nLength = Marshal.SizeOf(typeof(SECURITY_ATTRIBUTES));
        inherit.bInheritHandle = 1;
        IntPtr file = CreateFileW(output, GenericWrite, ShareReadWrite, ref inherit, CreateAlways, Normal, IntPtr.Zero);
        if (file == Invalid) throw new Win32Exception(Marshal.GetLastWin32Error(), "cannot write " + output);
        IntPtr nothing = CreateFileW("NUL", GenericRead, ShareReadWrite, ref inherit, OpenExisting, Normal, IntPtr.Zero);
        if (nothing == Invalid) {
            int failed = Marshal.GetLastWin32Error();
            CloseHandle(file);
            throw new Win32Exception(failed, "cannot open NUL");
        }
        STARTUPINFO startup = new STARTUPINFO();
        startup.cb = Marshal.SizeOf(typeof(STARTUPINFO));
        startup.dwFlags = (int)UseStdHandles;
        startup.hStdInput = nothing;
        startup.hStdOutput = file;
        startup.hStdError = file;
        PROCESS_INFORMATION information;
        // Detached: no console, so no console host (conhost.exe) is made for it, a process of its own that
        // ran unpinned on the cell's CPUs and was counted as their foreign use. Its output goes to the file.
        bool started = CreateProcessW(program, line, IntPtr.Zero, IntPtr.Zero, true, CreateSuspended | DetachedProcess,
            IntPtr.Zero, directory, ref startup, out information);
        int error = Marshal.GetLastWin32Error();
        CloseHandle(file);
        CloseHandle(nothing);
        if (!started) throw new Win32Exception(error, "cannot start " + program);
        if (!SetProcessAffinityMask(information.hProcess, new UIntPtr(mask))) {
            error = Marshal.GetLastWin32Error();
            TerminateProcess(information.hProcess, 1);
            CloseHandle(information.hThread);
            CloseHandle(information.hProcess);
            throw new Win32Exception(error, "cannot pin " + program);
        }
        ResumeThread(information.hThread);
        CloseHandle(information.hThread);
        WzPerfChild child = new WzPerfChild();
        child.Process = information.hProcess;
        child.Pid = information.dwProcessId;
        return child;
    }

    public static bool Wait(WzPerfChild child, double seconds) {
        double ms = Math.Max(0.0, Math.Min(seconds * 1000.0, 4000000000.0));
        return WaitForSingleObject(child.Process, (uint)ms) == 0;
    }

    public static bool Ended(WzPerfChild child) {
        return WaitForSingleObject(child.Process, 0) == 0;
    }

    // Set the named event the probe waits on (it makes it a moment after it starts, so it is looked for
    // again until the time is up), then wait; terminated when it has not ended by then. Whether it ended
    // on its own.
    public static bool Stop(WzPerfChild child, string name, int milliseconds) {
        DateTime until = DateTime.UtcNow.AddMilliseconds(milliseconds);
        while (!Ended(child)) {
            IntPtr handle = OpenEventW(EventModifyState, false, name);
            if (handle != IntPtr.Zero) {
                SetEvent(handle);
                CloseHandle(handle);
                break;
            }
            if (DateTime.UtcNow >= until) break;
            System.Threading.Thread.Sleep(20);
        }
        double left = (until - DateTime.UtcNow).TotalMilliseconds;
        if (WaitForSingleObject(child.Process, (uint)Math.Max(0.0, left)) == 0) return true;
        TerminateProcess(child.Process, 137);
        WaitForSingleObject(child.Process, 5000);
        return false;
    }

    public static int ExitCode(WzPerfChild child) {
        uint code;
        return GetExitCodeProcess(child.Process, out code) ? (int)code : -1;
    }

    // The user and the kernel seconds of every thread of the process.
    public static double[] Times(WzPerfChild child) {
        long created, exited, kernel, user;
        if (!GetProcessTimes(child.Process, out created, out exited, out kernel, out user)) return new double[] { 0.0, 0.0 };
        return new double[] { user / 1e7, kernel / 1e7 };
    }

    public static void Close(WzPerfChild child) {
        if (child.Process != IntPtr.Zero) {
            CloseHandle(child.Process);
            child.Process = IntPtr.Zero;
        }
    }

    // Each CPU's busy seconds, its whole seconds and its seconds of interrupts and deferred procedure calls
    // so far: busy is kernel less idle, less the time of interrupts and DPCs, plus user; whole is kernel
    // (which holds idle) plus user; the third is the interrupts' and DPCs' alone, which no process is
    // charged with and which the CPU spends all the same.
    public static double[][] Sample() {
        IntPtr buffer = Marshal.AllocHGlobal(PerformanceRecord * MaxCpus);
        try {
            int returned;
            int status = NtQuerySystemInformation(ProcessorPerformance, buffer, PerformanceRecord * MaxCpus, out returned);
            if (status != 0) throw new Win32Exception("NtQuerySystemInformation answered 0x" + status.ToString("X8"));
            int count = returned / PerformanceRecord;
            double[] busy = new double[count];
            double[] whole = new double[count];
            double[] irq = new double[count];
            for (int cpu = 0; cpu < count; cpu++) {
                int at = cpu * PerformanceRecord;
                long idle = Marshal.ReadInt64(buffer, at);
                long kernel = Marshal.ReadInt64(buffer, at + 8);
                long user = Marshal.ReadInt64(buffer, at + 16);
                long dpc = Marshal.ReadInt64(buffer, at + 24);
                long interrupt = Marshal.ReadInt64(buffer, at + 32);
                busy[cpu] = (kernel - idle - dpc - interrupt + user) / 1e7;
                whole[cpu] = (kernel + user) / 1e7;
                irq[cpu] = (dpc + interrupt) / 1e7;
            }
            return new double[][] { busy, whole, irq };
        } finally {
            Marshal.FreeHGlobal(buffer);
        }
    }

    // The host's timer resolution in microseconds: the current one, the finest a program may ask for and the
    // coarsest; null when the system does not say. The current one is the finest any process asked for, and holds
    // every wait of the host that a timeout ends.
    public static double[] TimerResolution() {
        uint coarsest, finest, current;
        if (NtQueryTimerResolution(out coarsest, out finest, out current) != 0) return null;
        return new double[] { current / 10.0, finest / 10.0, coarsest / 10.0 };
    }

    private static readonly Regex PidAtEnd = new Regex(@"\(\s*(\d+)\s*\)\s*$");

    private static int Column(string[] named, string prefix) {
        for (int i = 0; i < named.Length; i++) {
            if (named[i].StartsWith(prefix, StringComparison.Ordinal)) return i;
        }
        return -1;
    }

    private static string At(string[] fields, int index) {
        return index >= 0 && index < fields.Length ? fields[index].Trim() : "";
    }

    // The events of the programs pids in an xperf listing (xperf -i ETL -a dumper), by program: each system
    // call (SysClEnter) by the service it entered, named by its function where the listing resolved one and by
    // its address otherwise, and each event of the Winsock AFD provider by its name. The listing's header names
    // each event's columns; an event names its program by its 'Process Name ( PID)' column or, where it has none,
    // by its thread, which the thread events of the listing (PROC_THREAD) tie to a program.
    public static Dictionary<int, WzPerfCount> CountListing(string path, int[] pids) {
        Dictionary<int, WzPerfCount> counts = new Dictionary<int, WzPerfCount>();
        foreach (int pid in pids) counts[pid] = new WzPerfCount();
        Dictionary<string, string[]> columns = new Dictionary<string, string[]>();
        Dictionary<int, int> threads = new Dictionary<int, int>();
        bool inHeader = false;
        using (StreamReader reader = new StreamReader(path)) {
            string line;
            while ((line = reader.ReadLine()) != null) {
                string trimmed = line.Trim();
                if (trimmed == "BeginHeader") { inHeader = true; continue; }
                if (trimmed == "EndHeader") { inHeader = false; continue; }
                string[] fields = line.Split(',');
                if (fields.Length < 2) continue;
                string name = fields[0].Trim();
                if (inHeader) {
                    string[] named = new string[fields.Length];
                    for (int i = 0; i < fields.Length; i++) named[i] = fields[i].Trim();
                    columns[name] = named;
                    continue;
                }
                string[] said;
                if (!columns.TryGetValue(name, out said)) continue;
                int pid = -1;
                Match found = PidAtEnd.Match(At(fields, Column(said, "Process Name")));
                if (found.Success) pid = int.Parse(found.Groups[1].Value);
                int tid;
                bool hasThread = int.TryParse(At(fields, Column(said, "ThreadID")), out tid);
                if (name.StartsWith("T-Start", StringComparison.Ordinal) || name.StartsWith("T-DCStart", StringComparison.Ordinal)) {
                    if (pid >= 0 && hasThread) threads[tid] = pid;
                    continue;
                }
                if (pid < 0 && hasThread) {
                    int owner;
                    if (threads.TryGetValue(tid, out owner)) pid = owner;
                }
                WzPerfCount count;
                if (pid < 0 || !counts.TryGetValue(pid, out count)) continue;
                if (name == "SysClEnter") {
                    count.Syscalls++;
                    string service = At(fields, Column(said, "Image!Function"));
                    if (service == "") service = At(fields, Column(said, "ServiceAddr"));
                    if (service == "") service = "unnamed";
                    long seen;
                    count.Services.TryGetValue(service, out seen);
                    count.Services[service] = seen + 1;
                } else if (name.StartsWith("Microsoft-Windows-Winsock-AFD", StringComparison.Ordinal)) {
                    long seen;
                    count.Afd.TryGetValue(name, out seen);
                    count.Afd[name] = seen + 1;
                }
            }
        }
        return counts;
    }

    // Each logical CPU's physical core, by the order of the core's record; -1 for a CPU no record names.
    public static int[] CoreOf() {
        uint length = 0;
        GetLogicalProcessorInformation(IntPtr.Zero, ref length);
        IntPtr buffer = Marshal.AllocHGlobal((int)length);
        try {
            if (!GetLogicalProcessorInformation(buffer, ref length)) throw new Win32Exception(Marshal.GetLastWin32Error());
            int size = IntPtr.Size == 8 ? 32 : 24;
            int[] core = new int[MaxCpus];
            for (int cpu = 0; cpu < MaxCpus; cpu++) core[cpu] = -1;
            int index = 0;
            for (int at = 0; at + size <= (int)length; at += size) {
                ulong mask = unchecked((ulong)Marshal.ReadIntPtr(buffer, at).ToInt64());
                int relation = Marshal.ReadInt32(buffer, at + IntPtr.Size);
                if (relation != 0) continue;
                for (int cpu = 0; cpu < MaxCpus; cpu++) {
                    if (((mask >> cpu) & 1UL) != 0) core[cpu] = index;
                }
                index++;
            }
            return core;
        } finally {
            Marshal.FreeHGlobal(buffer);
        }
    }
}
'@
}

# -- small pieces ------------------------------------------------------------------------------------------

function Fail([string]$why) {
    [Console]::Out.WriteLine("perf-matrix-windows: NOT-MEASURED, $why")
    exit 2
}

function Say([string]$line) { [Console]::Out.WriteLine("perf-matrix-windows: $line") }

function Write-Text([string]$path, [string]$text) { [System.IO.File]::WriteAllText($path, $text, $Utf8) }

# A file another process may still hold open for writing.
function Read-Text([string]$path) {
    if (-not (Test-Path -LiteralPath $path)) { return '' }
    $stream = New-Object System.IO.FileStream($path, 'Open', 'Read', 'ReadWrite')
    try {
        $reader = New-Object System.IO.StreamReader($stream, $Utf8)
        return $reader.ReadToEnd()
    } finally {
        $stream.Dispose()
    }
}

# The file name of a package's DLL of $library: the one library's carries the ABI major its manifest states
# (pico_windows_package.py dll_file), the split form's keep their link's name.
function Get-PackageDll($manifest, [string]$library) {
    if ($manifest.form -ne 'single') { return "$library.dll" }
    $major = $manifest.core.abi_major
    if (($major -isnot [long] -and $major -isnot [int]) -or $major -lt 1) {
        Fail "the package's manifest states no ABI major its library is named with"
    }
    return "$library-$major.dll"
}

function Get-Prop($object, [string]$name) {
    if ($null -eq $object) { return $null }
    $property = $object.PSObject.Properties[$name]
    if ($null -eq $property) { return $null }
    return $property.Value
}

function Get-UtcText([string]$format) { return (Get-Date).ToUniversalTime().ToString($format) }

# '6,7' or '6-9,12' as the CPUs they name (nodrop.cpu_list).
function Get-CpuList([string]$spec) {
    $out = New-Object System.Collections.Generic.List[int]
    foreach ($part in $spec.Split(',')) {
        if ($part -match '^(\d+)-(\d+)$') {
            for ($cpu = [int]$Matches[1]; $cpu -le [int]$Matches[2]; $cpu++) { $out.Add($cpu) }
        } elseif ($part -match '^\d+$') {
            $out.Add([int]$part)
        } elseif ($part -ne '') {
            Fail "the CPU list '$spec' is not of the form 6,7 or 6-9,12"
        }
    }
    return ,$out.ToArray()
}

function Get-Mask([int[]]$cpus) {
    [uint64]$mask = 0
    foreach ($cpu in $cpus) { $mask = $mask -bor ([uint64]1 -shl $cpu) }
    return $mask
}

function Get-Words([string]$list) { return ,@($list.Split(',') | Where-Object { $_ -ne '' }) }

# -- the readers, as perf_matrix.py reads a program's lines --------------------------------------------------

# The key=value words of the last line 'perf_probe <role> ...' that carries every one of $keys, or $null.
function Get-Fields([string]$text, [string]$role, $keys) {
    $found = $null
    $prefix = "perf_probe $role "
    foreach ($line in ($text -split "\r?\n")) {
        if (-not $line.StartsWith($prefix)) { continue }
        $words = @{}
        foreach ($word in $line.Substring($prefix.Length).Split(' ')) {
            $at = $word.IndexOf('=')
            if ($at -gt 0) { $words[$word.Substring(0, $at)] = $word.Substring($at + 1) }
        }
        $all = $true
        foreach ($key in $keys) { if (-not $words.ContainsKey($key)) { $all = $false } }
        if ($all) { $found = $words }
    }
    return $found
}

function Get-LastWords([string]$text) {
    $lines = @($text -split "\r?\n" | Where-Object { $_.Trim() -ne '' })
    if ($lines.Count -eq 0) { return 'nothing' }
    $last = $lines[$lines.Count - 1]
    if ($last.Length -gt 160) { $last = $last.Substring(0, 160) }
    return $last
}

# -- the probes and the cells ------------------------------------------------------------------------------

$script:Live = New-Object System.Collections.ArrayList

function Start-ProbeProcess([string]$binary, [string]$role, [string[]]$words, [string]$side, [string]$tag) {
    $mask = if ($side -eq 'client') { $script:ClientMask } else { $script:ServerMask }
    $out = Join-Path $script:RunDir "$tag.$role.out"
    $program = Join-Path $script:BinDir $binary
    $child = [WzPerfNative]::Start($program, [string[]](@($role) + $words), $script:BinDir, $out, $mask)
    $probe = @{ Child = $child; Out = $out; Role = $role; Ended = $false }
    [void]$script:Live.Add($probe)
    return $probe
}

function Wait-Probe($probe, [double]$seconds) { return [WzPerfNative]::Wait($probe.Child, $seconds) }

# await_line of perf_matrix.py: the line of $role that carries $keys once the probe printed it, waited for up to
# $seconds; $null when it was not printed by then, or the process ended without it.
function Wait-Line($probe, [string]$role, $keys, [double]$seconds) {
    $until = [DateTime]::UtcNow.AddSeconds($seconds)
    while ($true) {
        $over = [WzPerfNative]::Ended($probe.Child)
        $found = Get-Fields (Read-Text $probe.Out) $role $keys
        if ($null -ne $found -or $over -or [DateTime]::UtcNow -ge $until) { return $found }
        Start-Sleep -Milliseconds 50
    }
}

function Stop-Probe($probe) {
    if ($probe.Ended) { return }
    [void][WzPerfNative]::Stop($probe.Child, "Local\perf_probe_stop_$($probe.Child.Pid)", 5000)
    $probe.Ended = $true
}

# The whole CPU of the ended process, its peak working set and the peak of its private commit (its own last
# line; 0 when it was ended before it printed one, as a child Linux could not reap has no rusage, and the commit
# $null when its line carries none, as a probe built before the figure prints).
function Get-Usage($probe) {
    $times = [WzPerfNative]::Times($probe.Child)
    $rss = 0
    $commit = $null
    $line = Get-Fields (Read-Text $probe.Out) 'usage' @('peak_rss_kib')
    if ($null -ne $line) {
        $rss = [long]$line['peak_rss_kib']
        if ($line.Contains('commit_peak_kib')) { $commit = [long]$line['commit_peak_kib'] }
    }
    return @{ User = [double]$times[0]; Sys = [double]$times[1]; Rss = $rss; Commit = $commit }
}

function Close-Probe($probe) {
    [WzPerfNative]::Close($probe.Child)
    $script:Live.Remove($probe)
}

function Stop-Live {
    foreach ($probe in @($script:Live)) {
        Stop-Probe $probe
        Close-Probe $probe
    }
}

function Get-ProcessFigures($client, $server) {
    $figures = [ordered]@{}
    $figures['cpu_user_s_client'] = $client.User
    $figures['cpu_sys_s_client'] = $client.Sys
    $figures['cpu_user_s_server'] = $server.User
    $figures['cpu_sys_s_server'] = $server.Sys
    $figures['rss_kib_client'] = $client.Rss
    $figures['rss_kib_server'] = $server.Rss
    $figures['rss_kib'] = $client.Rss + $server.Rss
    # Only where both sides printed it, as process_figures of perf_matrix.py keeps it.
    if ($null -ne $client.Commit -and $null -ne $server.Commit) {
        $figures['commit_peak_kib_client'] = $client.Commit
        $figures['commit_peak_kib_server'] = $server.Commit
        $figures['commit_peak_kib'] = $client.Commit + $server.Commit
    }
    return $figures
}

# rtt_figures of perf_matrix.py: a string (why the cell is lost) or the figures.
function Get-RttFigures($ping, $pong, $client, $server) {
    $counted = [long]$ping['round_trips']
    if ($counted -eq 0) { return "no round trip came back ($($ping['lost']) lost)" }
    $figures = [ordered]@{}
    $figures['rtt_p50_us'] = [double]$ping['p50_ns'] / 1e3
    $figures['rtt_p90_us'] = [double]$ping['p90_ns'] / 1e3
    $figures['rtt_p99_us'] = [double]$ping['p99_ns'] / 1e3
    $figures['rtt_mean_us'] = [double]$ping['mean_ns'] / 1e3
    $figures['rtt_min_us'] = [double]$ping['min_ns'] / 1e3
    $figures['rtt_max_us'] = [double]$ping['max_ns'] / 1e3
    $figures['round_trips'] = $counted
    $figures['lost'] = [long]$ping['lost']
    $figures['ping_cpu_ns_per_rtt'] = [double]$ping['cpu_ns'] / [math]::Max(1, [long]$ping['all_round_trips'])
    $figures['pong_cpu_ns_per_rtt'] = $null
    if ($null -ne $pong -and $pong['stopped_by'] -eq 'stop' -and [long]$pong['answered'] -gt 0) {
        $figures['pong_cpu_ns_per_rtt'] = [double]$pong['cpu_ns'] / [long]$pong['answered']
    }
    foreach ($entry in (Get-ProcessFigures $client $server).GetEnumerator()) { $figures[$entry.Key] = $entry.Value }
    return $figures
}

# thr_figures of perf_matrix.py: a string (why the cell is lost) or the figures.
function Get-ThrFigures($pub, $sub, $client, $server) {
    $pubStart = [long]$pub['start_ns']; $pubEnd = [long]$pub['end_ns']
    $subStart = [long]$sub['start_ns']; $subEnd = [long]$sub['end_ns']
    if (-not ($pubStart -le $subStart -and $subStart -le $subEnd -and $subEnd -le $pubEnd)) {
        return ("the subscriber's window was not inside the publisher's loop (window {0}..{1}, loop {2}..{3})" -f
                $sub['start_ns'], $sub['end_ns'], $pub['start_ns'], $pub['end_ns'])
    }
    $received = [long]$sub['received']; $sent = [long]$pub['sent']
    if ($received -eq 0 -or $sent -eq 0) { return "$sent put, $received delivered in the window" }
    $window = [double]$sub['window_ns'] / 1e9
    $pubCpu = [double]$pub['cpu_ns'] / $sent
    $subCpu = [double]$sub['cpu_ns'] / $received
    $figures = [ordered]@{}
    $figures['msgs_per_s'] = $received / $window
    $figures['bytes_per_s'] = [double]$sub['bytes'] / $window
    $figures['offered_msgs_per_s'] = $sent / ([double]$pub['elapsed_ns'] / 1e9)
    $figures['put_failed'] = [long]$pub['failed']
    $figures['cpu_ns_per_msg_pub'] = $pubCpu
    $figures['cpu_ns_per_msg_sub'] = $subCpu
    $figures['cpu_ns_per_msg'] = $pubCpu + $subCpu
    foreach ($entry in (Get-ProcessFigures $client $server).GetEnumerator()) { $figures[$entry.Key] = $entry.Value }
    return $figures
}

function Get-Or($words, [string]$key, [string]$default) {
    if ($words.ContainsKey($key)) { return $words[$key] }
    return $default
}

# delivery of perf_matrix.py: @{ Lost = why; Undelivered = whether puts that answered success never arrived } when
# the cell is lost, $null (no end marker came, on a transport of datagrams), or the puts that answered success and
# had not reached the subscriber by the publisher's end marker.
function Get-Delivery([string]$transport, $pub, $mark) {
    $sent = [long]$pub['sent']
    $stream = @($script:PlanDoc.stream_transports) -contains $transport
    if ($null -eq $mark) {
        if ($stream) {
            $why = ("the publisher's end marker ({0} put(s) of it answered success) did not reach the subscriber in {1} s, " +
                    "on a reliable stream under congestion control block") -f (Get-Or $pub 'end_marks' '?'), $script:PlanDoc.drain_s
            return @{ Lost = $why; Undelivered = $true }
        }
        return $null
    }
    if ([long]$mark['pub_sent'] -ne $sent) {
        return @{ Lost = "the end marker carried $($mark['pub_sent']) puts and the publisher said $sent"; Undelivered = $false }
    }
    $missing = $sent - [long]$mark['received_before_end']
    if ($stream -and $missing -ne 0) {
        $said = ("$sent puts answered success and $($mark['received_before_end']) reached the subscriber before the " +
                 "publisher's end marker, on a reliable stream under congestion control block: ")
        if ($missing -gt 0) { return @{ Lost = $said + "$missing answered success and were never delivered"; Undelivered = $true } }
        return @{ Lost = $said + "$(-$missing) more were delivered than were put"; Undelivered = $false }
    }
    return $missing
}

# offered_shortfall of perf_matrix.py: why a paced run did not offer $rate puts a second over its loop of $seconds,
# or $null when it did.
function Get-OfferedShortfall($pub, [double]$rate, [double]$seconds) {
    $rules = $script:PlanDoc.no_drop
    $reasons = New-Object System.Collections.Generic.List[string]
    $failed = [long]$pub['failed']
    $sent = [long]$pub['sent']
    $elapsed = [double]$pub['elapsed_ns'] / 1e9
    if ($failed -ne 0) { $reasons.Add("$failed put(s) failed") }
    if ($elapsed -gt $seconds * [double]$rules.overrun_share) { $reasons.Add(("the puts took {0:F2} s of {1}" -f $elapsed, $seconds)) }
    if ($sent -lt [double]$rules.offered_share * $rate * $seconds) { $reasons.Add(("{0} put of {1:F0} offered" -f $sent, ($rate * $seconds))) }
    if ($reasons.Count -eq 0) { return $null }
    return ($reasons -join '; ')
}

# stall_note of perf_matrix.py: which side stopped, in a throughput cell that delivered nothing.
function Get-StallNote($pub, $subEnd) {
    $start = [long]$pub['start_ns']
    $facts = New-Object System.Collections.Generic.List[string]
    $facts.Add("$(Get-Or $pub 'batch_cycles' '?') batch window(s)")
    $facts.Add("$($pub['failed']) put(s) failed")
    $lostMatch = [long](Get-Or $pub 'lost_match_ns' '0')
    if ($lostMatch -ne 0) {
        $facts.Add(("the publisher matched no subscriber from {0:F2} s into its loop" -f (($lostMatch - $start) / 1e9)))
    }
    $facts.Add("the publisher listed $(Get-Or $pub 'peers_at_end' '?') peer(s) at its end")
    if ($null -ne $subEnd) {
        $grew = [long]$subEnd['last_growth_ns']
        $when = if ($grew -ne 0) { "{0:F2} s into the publisher's loop" -f (($grew - $start) / 1e9) } else { 'never' }
        $facts.Add("the subscriber received $($subEnd['total']) in all, its count last grew $when, and it listed $($subEnd['peers']) peer(s) at its end")
    }
    if ($lostMatch -ne 0 -or (Get-Or $pub 'peers_at_end' '') -eq '0') {
        $side = 'the sending side lost the subscriber, and its puts went nowhere'
    } elseif ((Get-Or $pub 'matched_at_end' '') -eq '1' -and $null -ne $subEnd) {
        $side = 'the publisher still matched its subscriber at its end, so what stopped is on the receiving side or the link between'
    } else {
        $side = 'which side stopped is not told by these lines'
    }
    return "$side ($($facts -join '; '))"
}

function Test-PortFree([string]$transport, [int]$port) {
    try {
        if ($transport -eq 'tcp') {
            $listener = New-Object System.Net.Sockets.TcpListener([System.Net.IPAddress]::Loopback, $port)
            $listener.Start()
            $listener.Stop()
        } elseif ($transport -eq 'udp') {
            $at = New-Object System.Net.IPEndPoint([System.Net.IPAddress]::Loopback, $port)
            $socket = New-Object System.Net.Sockets.UdpClient($at)
            $socket.Close()
        } else {
            $socket = New-Object System.Net.Sockets.UdpClient($port)
            $socket.Close()
        }
        return $true
    } catch {
        return $false
    }
}

# endpoint_args of perf_matrix.py, at a port this host lets the transport bind: a Windows host reserves port
# ranges of its own (Hyper-V, WSL), and a port drawn inside one would lose the cell to the host.
function Get-Endpoints([string]$transport) {
    $port = 0
    for ($try = 0; $try -lt 50 -and $port -eq 0; $try++) {
        $candidate = 20000 + (Get-Random -Maximum 20000)
        if (Test-PortFree $transport $candidate) { $port = $candidate }
    }
    if ($port -eq 0) { Fail "no port from 20000 to 39999 could be bound for $transport in 50 draws" }
    if ($transport -eq 'tcp' -or $transport -eq 'udp') {
        $where = "$transport/127.0.0.1:$port"
        return @{ Server = @('-l', $where); Client = @('-e', $where, '-M') }
    }
    if ($transport -eq 'multicast') {
        $where = "udp/$($script:PlanDoc.group):$port#iface=$($script:GroupGuid)"
        return @{ Server = @('-l', $where); Client = @('-l', $where) }
    }
    Fail "no transport $transport on Windows"
}

# The pinned CPUs' busy seconds so far and their seconds of interrupts and DPCs, from one sample.
function Get-CpuBusy {
    $sample = [WzPerfNative]::Sample()
    $busy = 0.0
    $irq = 0.0
    foreach ($cpu in $script:PinnedCpus) {
        $busy += $sample[0][$cpu]
        $irq += $sample[2][$cpu]
    }
    return @{ Busy = $busy; Irq = $irq }
}

# The host's timer resolution in microseconds (NtQueryTimerResolution): @{ Current; Finest; Coarsest }, or $null
# when the system does not say.
function Get-TimerResolution {
    $said = [WzPerfNative]::TimerResolution()
    if ($null -eq $said) { return $null }
    return @{ Current = $said[0]; Finest = $said[1]; Coarsest = $said[2] }
}

# The timer resolution while a cell's two programs run, read half its warm-up after the client side started,
# when both have opened their sessions: the finest resolution a living process asked for holds the whole host.
function Get-CellResolution {
    Start-Sleep -Milliseconds ([int]($WarmupMs / 2))
    $said = Get-TimerResolution
    if ($null -eq $said) { return $null }
    return $said.Current
}

# The active power plan as powercfg states it ('Power Scheme GUID: <guid>  (<name>)'), or why it was not read.
function Get-PowerPlan {
    $ErrorActionPreference = 'Continue'
    $said = @(& powercfg.exe /getactivescheme 2>&1 | ForEach-Object { "$_".Trim() } | Where-Object { $_ -ne '' })
    if ($LASTEXITCODE -ne 0 -or $said.Count -eq 0) { return "unknown: powercfg /getactivescheme answered $LASTEXITCODE" }
    return $said[0]
}

$LF = [string][char]10
$CRLF = [string][char]13 + [string][char]10
$Q = '"'

# One run of a cell: @{ Lost = why } or @{ Figures }, and the CPU seconds its two processes had (Own). A throughput
# run with $rate above 0 offers that many puts a second (perf_probe.c -r). A loss of puts that answered success on a
# reliable stream says Undelivered, with what the run offered and delivered a second; a paced run that did not offer
# its rate says NotOffered.
function Invoke-CellOnce([string]$binary, [string]$transport, [bool]$batching, [string]$workload, [int]$size,
                         [string]$tag, [double]$rate = 0) {
    $flags = @()
    if ($batching) { $flags = @('-b') }
    $endpoints = Get-Endpoints $transport
    $settleMs = [int]([double]$script:PlanDoc.settle_s * 1000)
    $client = $null
    $server = $null
    $resolution = $null
    if ($workload -eq 'rtt') {
        $deadline = $WarmupMs / 1e3 + [double]$script:PlanDoc.ready_s + $Pings * 1e-3 +
                    ([math]::Floor($Pings / 10) + 1) * $TimeoutMs / 1e3 + 30
        $server = Start-ProbeProcess $binary 'pong' (@('-m', 'peer') + $endpoints.Server + $flags) 'server' $tag
        try {
            Start-Sleep -Milliseconds $settleMs
            $client = Start-ProbeProcess $binary 'ping' (@('-m', 'peer') + $endpoints.Client +
                @('-s', "$size", '-n', "$Pings", '-w', "$WarmupMs", '-o', "$TimeoutMs") + $flags) 'client' $tag
            $resolution = Get-CellResolution
            $done = Wait-Probe $client $deadline
            Stop-Probe $client
            [void](Wait-Probe $server 5.0)
        } finally {
            if ($null -ne $client) { Stop-Probe $client }
            Stop-Probe $server
        }
        $clientText = Read-Text $client.Out
        $serverText = Read-Text $server.Out
        if (-not $done) {
            $result = @{ Lost = ("ping did not finish in {0:F0} s" -f $deadline) }
        } else {
            $ping = Get-Fields $clientText 'ping' $script:PlanDoc.line_keys.ping
            if ($null -eq $ping) {
                $result = @{ Lost = "ping gave no result; it said: $(Get-LastWords $clientText); pong said: $(Get-LastWords $serverText)" }
            } else {
                $pong = Get-Fields $serverText 'pong' $script:PlanDoc.line_keys.pong
                $figures = Get-RttFigures $ping $pong (Get-Usage $client) (Get-Usage $server)
                if ($figures -is [string]) { $result = @{ Lost = $figures } } else { $result = @{ Figures = $figures } }
            }
        }
    } else {
        $pubSeconds = [int]([math]::Ceiling($WarmupMs / 1e3 + $WindowS)) + [int]$script:PlanDoc.pub_tail_s
        $server = Start-ProbeProcess $binary 'sub' (@('-m', 'peer') + $endpoints.Server +
            @('-w', "$WarmupMs", '-t', "$WindowS")) 'server' $tag
        $ended = $false
        try {
            Start-Sleep -Milliseconds $settleMs
            $paced = @()
            if ($rate -gt 0) { $paced = @('-r', $rate.ToString('F1', [Globalization.CultureInfo]::InvariantCulture)) }
            $client = Start-ProbeProcess $binary 'pub' (@('-m', 'peer') + $endpoints.Client +
                @('-s', "$size", '-t', "$pubSeconds") + $paced + $flags) 'client' $tag
            $resolution = Get-CellResolution
            # The publisher keeps its session after its result, so what it sent is not cut off by its close while
            # the subscriber still reads it; both are stopped once the subscriber said what reached it.
            $said = Wait-Line $client 'pub' $script:PlanDoc.line_keys.pub ($pubSeconds + [double]$script:PlanDoc.ready_s + 30)
            if ($null -ne $said) {
                $drain = if (@($script:PlanDoc.stream_transports) -contains $transport) { [double]$script:PlanDoc.drain_s } else { [double]$script:PlanDoc.mark_wait_s }
                [void](Wait-Line $server 'sub' $script:PlanDoc.line_keys.sub_mark $drain)
            } else {
                $ended = [WzPerfNative]::Ended($client.Child)
            }
        } finally {
            if ($null -ne $client) { Stop-Probe $client }
            Stop-Probe $server
        }
        $clientText = Read-Text $client.Out
        $serverText = Read-Text $server.Out
        $put = Get-Fields $clientText 'pub' $script:PlanDoc.line_keys.pub
        $got = Get-Fields $serverText 'sub' $script:PlanDoc.line_keys.sub
        if ($null -eq $put) {
            if ($ended) {
                $result = @{ Lost = "pub gave no result; it said: $(Get-LastWords $clientText)" }
            } else {
                $result = @{ Lost = 'pub did not finish in time' }
            }
        } elseif ($null -eq $got) {
            $result = @{ Lost = "sub gave no window; it said: $(Get-LastWords $serverText)" }
        } else {
            # The loss of puts is read first, as perf_matrix.py reads it: a reference that lost some is searched even
            # when its subscriber was handed nothing in its window.
            $missing = Get-Delivery $transport $put (Get-Fields $serverText 'sub' $script:PlanDoc.line_keys.sub_mark)
            $figures = Get-ThrFigures $put $got (Get-Usage $client) (Get-Usage $server)
            $short = $null
            if ($missing -isnot [hashtable] -and $figures -isnot [string]) {
                if ($null -ne $missing) { $figures['undelivered'] = $missing }
                if ($rate -gt 0) { $short = Get-OfferedShortfall $put $rate $pubSeconds }
            }
            if ($missing -is [hashtable]) {
                $note = Get-StallNote $put (Get-Fields $serverText 'sub' $script:PlanDoc.line_keys.sub_end)
                $elapsed = [double]$put['elapsed_ns'] / 1e9
                $window = [double]$got['window_ns'] / 1e9
                $offered = if ($elapsed -gt 0) { [double]$put['sent'] / $elapsed } else { 0.0 }
                $delivered = if ($window -gt 0) { [double]$got['received'] / $window } else { 0.0 }
                $result = @{ Lost = "$($missing.Lost); $note"; Undelivered = $missing.Undelivered; Offered = $offered;
                             Delivered = $delivered }
            } elseif ($figures -is [string]) {
                $note = Get-StallNote $put (Get-Fields $serverText 'sub' $script:PlanDoc.line_keys.sub_end)
                $result = @{ Lost = "$figures; $note" }
            } elseif ($null -ne $short) {
                $result = @{ Lost = ("{0:F0} puts a second were not offered: {1}" -f $rate, $short); NotOffered = $true }
            } else {
                $result = @{ Figures = $figures }
            }
        }
    }
    $own = 0.0
    $probes = New-Object System.Collections.ArrayList
    foreach ($probe in @($client, $server)) {
        if ($null -ne $probe) {
            $times = [WzPerfNative]::Times($probe.Child)
            $own += $times[0] + $times[1]
            [void]$probes.Add(@{ Role = $probe.Role; Pid = $probe.Child.Pid; Out = $probe.Out })
            Close-Probe $probe
        }
    }
    $result['Own'] = $own
    $result['Resolution'] = $resolution
    $result['Probes'] = $probes
    return $result
}

# Matrix.timed of perf_matrix.py: run until the cell gave figures while the pinned CPUs were used by nothing
# else, up to the plan's runs; a lost run ends the cell at once.
# A paced run's loss of puts, or its rate not offered, stands only when the pinned CPUs were quiet, as its figures do.
function Invoke-Timed([string]$binary, [string]$transport, [bool]$batching, [string]$workload, [int]$size,
                      [string]$tag, [double]$rate = 0) {
    $shares = New-Object System.Collections.Generic.List[string]
    $runs = [int]$script:PlanDoc.max_runs
    for ($run = 0; $run -lt $runs; $run++) {
        $before = Get-CpuBusy
        $clock = [System.Diagnostics.Stopwatch]::StartNew()
        $result = Invoke-CellOnce $binary $transport $batching $workload $size $tag $rate
        $wall = $clock.Elapsed.TotalSeconds
        $lost = $null
        if ($result.ContainsKey('Lost')) {
            $lost = @{ Status = 'lost'; Why = $result.Lost; Undelivered = [bool]$result.Undelivered;
                       NotOffered = [bool]$result.NotOffered; Offered = $result.Offered; Delivered = $result.Delivered }
            if (-not ($rate -gt 0 -and ($lost.Undelivered -or $lost.NotOffered))) { return $lost }
        }
        $after = Get-CpuBusy
        $span = $wall * $script:PinnedCpus.Count
        $foreign = [math]::Max(0.0, $after.Busy - $before.Busy - $result.Own) / $span
        # Recorded beside the share, not judged: no process is charged with it, and a driver's DPCs on a
        # pinned CPU delay a side as another process's time does.
        $irq = [math]::Max(0.0, $after.Irq - $before.Irq) / $span
        if ($foreign -le [double]$script:PlanDoc.foreign_limit) {
            if ($null -ne $lost) { return $lost }
            return @{ Status = 'measured'; Figures = $result.Figures; Foreign = $foreign; Irq = $irq;
                      Resolution = $result.Resolution }
        }
        $shares.Add(("{0:F0}%" -f ($foreign * 100)))
        Start-Sleep -Seconds 5
    }
    return @{ Status = 'disturbed'; Why = "the pinned CPUs were used by something else in $runs runs ($($shares -join ', '))" }
}

# no_drop_rate of perf_matrix.py: the highest paced rate at which a reference whose saturating run ($lost, from
# Invoke-Timed) lost puts it answered success for delivers every put it offered, by the plan's rules; the paced
# run's result with the search beside it (NoDrop), or a lost result when no rate stood. A disturbed run, or a loss of
# another kind, ends the search with it.
function Invoke-NoDropSearch([string]$binary, [string]$transport, [bool]$batching, [int]$size, [string]$tag, $lost) {
    $rules = $script:PlanDoc.no_drop
    $resolution = [double]$rules.resolution
    $limit = [int]$rules.max_runs
    $log = New-Object System.Collections.Generic.List[string]
    $failing = [math]::Max([double]$lost.Offered, [double]$lost.Delivered)
    # A run whose subscriber was handed nothing in its window gives no delivered rate; its offered one bounds it.
    $base = if ([double]$lost.Delivered -gt 0) { [double]$lost.Delivered } else { [double]$lost.Offered }
    $floor = $base * [double]$rules.floor_share
    $rate = $base * (1 - $resolution)
    $best = $null
    $bestRate = 0.0
    while ($true) {
        if ($null -eq $best) {
            if ($rate -lt $floor -or $log.Count -ge $limit) {
                return @{ Status = 'lost'; Why = ("{0}; no paced rate down to {1:F4} of it delivered whole ({2})" -f
                                                  $lost.Why, [double]$rules.floor_share, ($log -join '; ')) }
            }
            $asked = $rate
        } else {
            if (($failing - $bestRate) -le $resolution * $bestRate -or $log.Count -ge $limit) { break }
            $asked = ($failing + $bestRate) / 2
        }
        $tried = Invoke-Timed $binary $transport $batching 'thr' $size ("{0}-paced{1:F0}" -f $tag, $asked) $asked
        if ($tried.Status -eq 'measured') {
            $best = $tried
            $bestRate = $asked
            $log.Add(("{0:F0} a second: delivered whole" -f $asked))
        } elseif ($tried.Status -eq 'lost' -and ($tried.Undelivered -or $tried.NotOffered)) {
            $failing = $asked
            $log.Add(("{0:F0} a second: {1}" -f $asked, $tried.Why))
            if ($null -eq $best) { $rate = $asked / 2 }
        } else {
            return $tried
        }
    }
    $best['NoDrop'] = [ordered]@{ rate = $bestRate; saturated_offered_msgs_per_s = $lost.Offered;
                                  saturated_msgs_per_s = $lost.Delivered; saturated_lost = $lost.Why; runs = @($log) }
    return $best
}

function Get-NotApplicable([string]$arm, [string]$transport) {
    return Get-Prop $script:PlanDoc.not_applicable "$arm/$transport"
}

# binary_name of perf_matrix.py, under the bin directory: arm W's udp cells run on its udp build, in a directory
# of its own beside its own DLL (Invoke-Build), and arm B's two builds likewise, each beside its own DLL. The
# program transport is not run on Windows.
function Get-ProbeBinary([string]$arm, [string]$transport) {
    if ($arm -eq 'W' -and $transport -eq 'udp') { return 'udp\perf_probe_Wudp.exe' }
    if ($arm -eq 'B' -and $transport -eq 'udp') { return 'base\udp\perf_probe_Budp.exe' }
    if ($arm -eq 'B') { return 'base\perf_probe_B.exe' }
    return "perf_probe_$arm.exe"
}

function Invoke-MatrixCell([string]$arm, [string]$transport, [bool]$batching, [string]$workload, [int]$size,
                           [int]$rep) {
    $cell = [ordered]@{ arm = $arm; transport = $transport; batching = $batching; workload = $workload; size = $size;
                        rep = $rep }
    $why = Get-NotApplicable $arm $transport
    if ($null -ne $why) {
        $cell['status'] = 'not-applicable'; $cell['why'] = $why; $cell['figures'] = [ordered]@{}
        return $cell
    }
    $mark = if ($batching) { 'b' } else { 'n' }
    $tag = "r$rep-$arm-$transport-$mark-$workload-$size"
    $binary = Get-ProbeBinary $arm $transport
    $result = Invoke-Timed $binary $transport $batching $workload $size $tag
    if ($result.Status -eq 'lost' -and $result.Undelivered -and (@($script:PlanDoc.no_drop.arms) -contains $arm)) {
        $result = Invoke-NoDropSearch $binary $transport $batching $size $tag $result
    }
    if ($result.Status -eq 'measured') {
        $cell['status'] = 'measured'; $cell['figures'] = $result.Figures; $cell['foreign_share'] = $result.Foreign
        $cell['irq_share'] = $result.Irq
        if ($null -ne $result.Resolution) { $cell['timer_resolution_us'] = $result.Resolution }
        if ($result.ContainsKey('NoDrop')) { $cell['no_drop'] = $result.NoDrop }
    } else {
        $cell['status'] = 'lost'; $cell['why'] = $result.Why; $cell['figures'] = [ordered]@{}
        if ($result.Status -eq 'disturbed') { $cell['disturbed'] = $true }
    }
    return $cell
}

# -- the summary, as perf_matrix.py summarizes a run -------------------------------------------------------

function Get-Median($values) {
    $sorted = @($values | Sort-Object)
    $n = $sorted.Count
    if ($n % 2 -eq 1) { return [double]$sorted[($n - 1) / 2] }
    return ([double]$sorted[$n / 2 - 1] + [double]$sorted[$n / 2]) / 2
}

# A figure perf_matrix.numbers keeps: a number, not a flag and not a figure the cell could not give.
function Test-Number($value) { return ($null -ne $value -and $value -isnot [bool] -and $value -is [ValueType]) }

# median_ratios of perf_matrix.py: arm W's median over the other arm's, for each figure both have.
function Get-MedianRatios($arms, [string]$other) {
    $ratio = [ordered]@{}
    if ($arms.Contains($other) -and $arms.Contains('W')) {
        foreach ($figure in @($arms['W'].median.Keys)) {
            $reference = $arms[$other].median[$figure]
            if ($null -ne $reference -and $reference -ne 0) { $ratio[$figure] = $arms['W'].median[$figure] / $reference }
        }
    }
    return $ratio
}

function Get-Summary($cells) {
    $order = @($script:PlanDoc.transports)
    $groups = @{}
    foreach ($cell in $cells) {
        $key = '{0}|{1}|{2}|{3}' -f $cell.transport, $cell.batching, $cell.workload, $cell.size
        if (-not $groups.ContainsKey($key)) {
            $groups[$key] = @{ Transport = $cell.transport; Batching = $cell.batching; Workload = $cell.workload;
                               Size = $cell.size; Arms = @{} }
        }
        $arms = $groups[$key].Arms
        if (-not $arms.ContainsKey($cell.arm)) {
            $arms[$cell.arm] = @{ Figures = New-Object System.Collections.ArrayList; Lost = 0; Status = @{};
                                  Foreign = $null; Irq = $null }
        }
        $arm = $arms[$cell.arm]
        $arm.Status[$cell.status] = $true
        if ($cell.status -eq 'measured') {
            [void]$arm.Figures.Add($cell.figures)
            # The most any measured repetition of the row's arm shared its CPUs, so a row says how quiet
            # the host was when it was read.
            if ($cell.Contains('foreign_share')) { $arm.Foreign = [math]::Max([double]$arm.Foreign, [double]$cell.foreign_share) }
            if ($cell.Contains('irq_share')) { $arm.Irq = [math]::Max([double]$arm.Irq, [double]$cell.irq_share) }
        }
        elseif ($cell.status -eq 'lost') { $arm.Lost++ }
    }
    $sorted = @($groups.Values | Sort-Object @{ Expression = { [array]::IndexOf($order, $_.Transport) } },
                                              @{ Expression = { [int]$_.Batching } },
                                              @{ Expression = { $_.Workload } },
                                              @{ Expression = { [int]$_.Size } })
    $rows = New-Object System.Collections.ArrayList
    foreach ($group in $sorted) {
        $arms = [ordered]@{}
        foreach ($name in @($group.Arms.Keys | Sort-Object)) {
            $arm = $group.Arms[$name]
            $names = @($arm.Figures | ForEach-Object { $f = $_; @($f.Keys) | Where-Object { Test-Number $f[$_] } } |
                       Sort-Object -Unique)
            $median = [ordered]@{}
            foreach ($figure in $names) {
                $values = @($arm.Figures | Where-Object { Test-Number $_[$figure] } | ForEach-Object { $_[$figure] })
                $median[$figure] = Get-Median $values
            }
            $arms[$name] = [ordered]@{ measured = $arm.Figures.Count; lost = $arm.Lost;
                                       not_applicable = $arm.Status.ContainsKey('not-applicable'); median = $median;
                                       foreign_max = $arm.Foreign; irq_max = $arm.Irq }
        }
        $row = [ordered]@{ transport = $group.Transport; batching = $group.Batching; workload = $group.Workload;
                           size = $group.Size; arms = $arms; w_over_p = (Get-MedianRatios $arms 'P') }
        if ($arms.Contains('B')) { $row['w_over_b'] = Get-MedianRatios $arms 'B' }
        [void]$rows.Add($row)
    }
    return ,$rows
}

function Format-Figure($value, [string]$spec) {
    if ($null -eq $value) { return '-' }
    return ([double]$value).ToString($spec, [System.Globalization.CultureInfo]::InvariantCulture)
}

function Get-ReportLines($rows) {
    $out = New-Object System.Collections.Generic.List[string]
    foreach ($row in $rows) {
        $state = if ($row.batching) { 'on' } else { 'off' }
        $out.Add(("{0} batching={1} {2} {3} B" -f $row.transport, $state, $row.workload, $row.size))
        foreach ($name in @('P', 'W', 'B')) {
            if ($row.arms.Contains($name)) {
                $arm = $row.arms[$name]
                $said = if ($arm.not_applicable) { 'not applicable' } else { "$($arm.measured) measured, $($arm.lost) lost" }
                if ($null -ne $arm.foreign_max) { $said += ", foreign share at most $(Format-Figure ($arm.foreign_max * 100) 'F2')%" }
                if ($null -ne $arm.irq_max) { $said += ", interrupts and DPCs at most $(Format-Figure ($arm.irq_max * 100) 'F2')%" }
                $out.Add("  $($name): $said")
            }
        }
        $names = @($row.arms.Values | ForEach-Object { @($_.median.Keys) } | Sort-Object -Unique)
        foreach ($figure in $names) {
            $p = if ($row.arms.Contains('P')) { Format-Figure $row.arms['P'].median[$figure] 'G4' } else { '-' }
            $w = if ($row.arms.Contains('W')) { Format-Figure $row.arms['W'].median[$figure] 'G4' } else { '-' }
            $r = Format-Figure $row.w_over_p[$figure] 'F3'
            $better = Get-Prop $script:PlanDoc.metrics $figure
            if ($null -eq $better) { $better = '?' }
            $line = "    {0,-22} P {1,12}  W {2,12}  W/P {3,7}" -f $figure, $p, $w, $r
            if ($row.Contains('w_over_b')) {
                $b = if ($row.arms.Contains('B')) { Format-Figure $row.arms['B'].median[$figure] 'G4' } else { '-' }
                $line += ("  B {0,12}  W/B {1,7}" -f $b, (Format-Figure $row.w_over_b[$figure] 'F3'))
            }
            $out.Add(("{0}  ({1} is better)" -f $line, $better))
        }
    }
    return ,$out
}

# -- the build -------------------------------------------------------------------------------------------

# What a failed step wrote, printed: a log that is only named hides the cause from a run read later. The
# lines that state an error come first, since the summary MSBuild ends with can push them out of the tail.
function Show-Log([string]$path) {
    $lines = @((Read-Text $path) -split "\r?\n" | Where-Object { $_.Trim() -ne '' })
    if ($lines.Count -eq 0) { Say "$path is empty or missing"; return }
    $errors = @($lines | Where-Object { $_ -match 'CMake Error|\berror [A-Z]{1,4}[0-9]+\b|fatal error' } |
                Select-Object -First 40)
    Say "$path, the first $($errors.Count) lines that state an error:"
    foreach ($line in $errors) { [Console]::Out.WriteLine("  $line") }
    $tail = @($lines | Select-Object -Last 60)
    Say "$path, its last $($tail.Count) lines:"
    foreach ($line in $tail) { [Console]::Out.WriteLine("  $line") }
}

# A step run by Invoke-InVs failed: its log printed, and the environment's own when cl was never found,
# since that is where vcvarsall.bat said why.
function Fail-WithLog([string]$why, [string]$log) {
    Show-Log $log
    if ((Read-Text $log) -notmatch '\\cl\.exe') { Show-Log ($log + '.vcvars') }
    Fail "$why (see $log)"
}

function Find-VsWhere {
    $vswhere = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (-not (Test-Path -LiteralPath $vswhere)) { Fail 'no vswhere.exe: the MSVC toolchain is not installed' }
    return $vswhere
}

function Find-VsRoot([string]$vswhere) {
    $found = & $vswhere -latest -products '*' -property installationPath | Select-Object -First 1
    if (-not $found) { Fail 'vswhere names no Visual Studio installation' }
    return "$found".Trim()
}

# The generator of the installation vcvarsall.bat is taken from, as this CMake names it: a host moves to
# the next Visual Studio on its own schedule, so a generator named here once outlives it.
function Find-Generator([string]$vswhere, [string]$cmakeExe) {
    $version = & $vswhere -latest -products '*' -property installationVersion | Select-Object -First 1
    if ("$version".Trim() -notmatch '^([0-9]+)\.') { Fail "vswhere names no version of the Visual Studio installation ('$version')" }
    $major = $Matches[1]
    $named = @(& $cmakeExe --help | ForEach-Object {
        if ("$_" -match "^\*?\s+(Visual Studio $major [0-9]{4})(?=\s|$)") { $Matches[1] }
    } | Select-Object -First 1)
    if ($named.Count -ne 1) { Fail "$cmakeExe names no generator of Visual Studio $major; name one with -Generator" }
    return $named[0]
}

function Find-CMake {
    if ($CMake) { return $CMake }
    $onPath = Get-Command cmake.exe -ErrorAction SilentlyContinue
    if ($onPath) { return $onPath.Path }
    $installed = Join-Path $env:ProgramFiles 'CMake\bin\cmake.exe'
    if (Test-Path -LiteralPath $installed) { return $installed }
    Fail "no cmake.exe on PATH or at $installed; name one with -CMake"
}

# Batch lines run in the environment vcvarsall.bat sets up for the plan's width, each line's output appended to $log; the
# exit status of the first line that failed, or 0.
function Invoke-InVs([string]$name, [string[]]$lines, [string]$log) {
    $bat = Join-Path $script:WorkDir "$name.bat"
    # vcvarsall.bat's own exit status is not its verdict (an optional component it looks for and lacks sets
    # it), so what is asked of it is that cl is then found.
    # VsDevCmd starts a telemetry helper that inherits the redirected handle and keeps the log open, so a
    # later line cannot append to it: the helper is switched off, and the environment's own output goes to
    # a file of its own.
    $text = '@echo off' + $CRLF + 'set VSCMD_SKIP_SENDTELEMETRY=1' + $CRLF + 'call ' + $Q + $script:VcVars + $Q + ' ' + $script:PlanDoc.vcvars + ' > ' + $Q + $log + '.vcvars' + $Q + ' 2>&1' + $CRLF +
            'where cl >> ' + $Q + $log + $Q + ' 2>&1' + $CRLF + 'if errorlevel 1 exit /b 1' + $CRLF
    foreach ($line in $lines) {
        $text += $line + ' >> ' + $Q + $log + $Q + ' 2>&1' + $CRLF + 'if errorlevel 1 exit /b 1' + $CRLF
    }
    $text += 'exit /b 0' + $CRLF
    [System.IO.File]::WriteAllText($bat, $text, [System.Text.Encoding]::ASCII)
    $null = & cmd.exe /d /c $bat
    return $LASTEXITCODE
}

# The switches pico's generated config.h states, as wz_config.pico_flag_states reads them: those it turns on.
function Get-SwitchesOn([string]$header) {
    $on = @{}
    foreach ($line in ($header -split "\r?\n")) {
        if ($line -match '^\s*#\s*define\s+(Z_FEATURE_[A-Z0-9_]+)\s+([01])\b') {
            if ($Matches[2] -eq '1') { $on[$Matches[1]] = $true }
        } elseif ($line -match '^\s*#\s*define\s+(Z_FEATURE_[A-Z0-9_]+)\s*(?://.*|/\*.*)?$') {
            $on[$Matches[1]] = $true
        }
    }
    return $on
}

# The cache entries of pico's own options and of the build's type, generator and flags, as CMake holds them
# after the configure: what the build was, not what it was asked. None of them names a path of this machine.
function Get-CacheOptions([string]$cache) {
    $out = [ordered]@{}
    $wanted = '^(Z_[A-Z0-9_]+|ZP_[A-Z0-9_]+|ZENOH_[A-Z0-9_]+|BATCH_[A-Z0-9_]+|FRAG_[A-Z0-9_]+|BUILD_SHARED_LIBS|' +
              'BUILD_EXAMPLES|BUILD_TESTING|CMAKE_BUILD_TYPE|CMAKE_GENERATOR|CMAKE_GENERATOR_PLATFORM|CMAKE_C_FLAGS|' +
              'CMAKE_C_FLAGS_RELEASE|CMAKE_SHARED_LINKER_FLAGS|CMAKE_SHARED_LINKER_FLAGS_RELEASE):([A-Z]+)=(.*)$'
    foreach ($line in ($cache -split "\r?\n")) {
        if ($line -match $wanted -and $Matches[2] -ne 'INTERNAL') { $out[$Matches[1]] = $Matches[3] }
    }
    return $out
}

function Reset-Directory([string]$path) {
    if (Test-Path -LiteralPath $path) { Remove-Item -Recurse -Force -LiteralPath $path }
    [void](New-Item -ItemType Directory -Path $path)
}

# A package the plan names by its digest ($planned), and no other: unpacked afresh under the work directory
# ($into), its DLLs copied to $bin, which is emptied first. Its top directory and its manifest.
function Expand-PlannedPackage([string]$archive, $planned, [string]$said, [string]$into, [string]$bin) {
    $digest = (Get-FileHash -Algorithm SHA256 -LiteralPath $archive).Hash.ToLowerInvariant()
    if ($digest -ne $planned.sha256) {
        Fail "$archive is not $said the plan was made from (sha256 $digest, the plan's $($planned.sha256))"
    }
    $unpacked = Join-Path $script:WorkDir $into
    Reset-Directory $unpacked
    Expand-Archive -LiteralPath $archive -DestinationPath $unpacked
    $tops = @(Get-ChildItem -LiteralPath $unpacked -Directory)
    if ($tops.Count -ne 1) { Fail "$archive is not one package directory" }
    $top = $tops[0].FullName
    $manifest = Get-Content -Raw -LiteralPath (Join-Path $top 'manifest.json') | ConvertFrom-Json
    if ($manifest.target -ne $script:PlanDoc.package.target) { Fail "the target $($manifest.target) of $said is not the plan's" }
    Reset-Directory $bin
    foreach ($library in @($manifest.libraries)) {
        Copy-Item -LiteralPath (Join-Path $top "release\bin\$(Get-PackageDll $manifest $library)") -Destination $bin
    }
    return @{ Top = $top; Manifest = $manifest }
}

function Invoke-Build {
    $named = @(@('-PicoSource', $PicoSource), @('-Package', $Package), @('-UdpPackage', $UdpPackage), @('-Probe', $Probe))
    if ($script:HasBase) {
        $named += @(@('-BasePackage', $BasePackage), @('-BaseUdpPackage', $BaseUdpPackage))
    } elseif ($BasePackage -or $BaseUdpPackage) {
        Fail 'the plan carries no package before: make it with perf_matrix.py windows-plan PACKAGE UDP_PACKAGE OUT BASE BASE_UDP'
    }
    foreach ($given in $named) {
        if (-not $given[1] -or -not (Test-Path -LiteralPath $given[1])) { Fail "$($given[0]) names nothing ('$($given[1])')" }
    }
    $picoTree = (Resolve-Path -LiteralPath $PicoSource).Path
    $probeSource = (Resolve-Path -LiteralPath $Probe).Path
    # An archive of the pinned tree (git archive --prefix=zenoh-pico/) is unpacked afresh: pico's configure
    # writes zenoh-pico.h into its source tree.
    if ($picoTree -like '*.zip') {
        $unpackedPico = Join-Path $script:WorkDir 'pico-src'
        Reset-Directory $unpackedPico
        Expand-Archive -LiteralPath $picoTree -DestinationPath $unpackedPico
        $picoTops = @(Get-ChildItem -LiteralPath $unpackedPico -Directory)
        if ($picoTops.Count -ne 1) { Fail "$PicoSource holds not one directory" }
        $picoTree = $picoTops[0].FullName
    }
    if (-not (Test-Path -LiteralPath (Join-Path $picoTree 'CMakeLists.txt'))) { Fail "$picoTree is no zenoh-pico tree (no CMakeLists.txt)" }
    $vswhere = Find-VsWhere
    $vsRoot = Find-VsRoot $vswhere
    $script:VcVars = Join-Path $vsRoot 'VC\Auxiliary\Build\vcvarsall.bat'
    if (-not (Test-Path -LiteralPath $script:VcVars)) { Fail "no vcvarsall.bat at $script:VcVars" }
    $cmakeExe = Find-CMake
    # A derived generator is held to the installation it was derived from; a named one is CMake's to place.
    if ($Generator) {
        $generatorName = $Generator
        $instance = ''
    } else {
        $generatorName = Find-Generator $vswhere $cmakeExe
        $instance = ' ' + $Q + '-DCMAKE_GENERATOR_INSTANCE=' + $vsRoot.Replace('\', '/') + $Q
    }

    # Arm W: the package the plan was made from. The bin directory holds every other arm's below it, so it is
    # emptied first and the others after it, each directory before the one inside it.
    $wz = Expand-PlannedPackage $Package $script:PlanDoc.package 'the package' 'package' $script:BinDir
    $top = $wz.Top
    $manifest = $wz.Manifest

    # Arm W's udp build: arm W's build with the udp/ listener, which the plan held to arm W's (windows_udp_plan).
    # Its DLL has arm W's name, so its probe and its DLL lie in a directory of their own, where the probe loads
    # the DLL beside it (perf_probe_Wudp on Linux, with its own run path).
    $wzUdp = Expand-PlannedPackage $UdpPackage $script:PlanDoc.udp_package 'the udp package' 'package-udp' $script:UdpBinDir
    $udpTop = $wzUdp.Top
    $udpManifest = $wzUdp.Manifest

    # Arm B: the package before and its udp build, which the plan held to arm W's build (windows_base_plan).
    # Their DLLs have arm W's names too, so each lies with its probe in a directory of its own.
    $base = $null
    $baseUdp = $null
    if ($script:HasBase) {
        $base = Expand-PlannedPackage $BasePackage $script:PlanDoc.base_package 'the package before' 'package-base' $script:BaseBinDir
        $baseUdp = Expand-PlannedPackage $BaseUdpPackage $script:PlanDoc.base_udp_package 'the udp package before' 'package-base-udp' $script:BaseUdpBinDir
    }

    # Arm P: pico configured as capability_cost_gate.pico_reference_tree configures it, in a fresh tree, since
    # CMake keeps the flags of the first configure of a directory.
    $build = Join-Path $script:WorkDir 'pico-build'
    if (Test-Path -LiteralPath $build) { Remove-Item -Recurse -Force -LiteralPath $build }
    $switches = @($script:PlanDoc.reference_switches.PSObject.Properties | Sort-Object Name)
    $defines = ($switches | ForEach-Object { '-D' + $_.Name + '=' + $_.Value }) -join ' '
    $configure = $Q + $cmakeExe + $Q + ' -S ' + $Q + $picoTree + $Q + ' -B ' + $Q + $build + $Q + ' -G ' + $Q + $generatorName + $Q +
                 ' -A ' + $script:PlanDoc.reference_cmake_platform + $instance + ' -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=ON -DBUILD_EXAMPLES=OFF -DBUILD_TESTING=OFF ' + $defines
    $compile = $Q + $cmakeExe + $Q + ' --build ' + $Q + $build + $Q + ' --config Release --parallel'
    $log = Join-Path $script:WorkDir 'build-reference.log'
    if ((Invoke-InVs 'build-reference' @($configure, $compile) $log) -ne 0) { Fail-WithLog 'the zenoh-pico reference did not build' $log }
    $dll = @(Get-ChildItem -LiteralPath $build -Recurse -Filter 'zenohpico.dll' | Where-Object { $_.FullName -notmatch '\\CMakeFiles\\' })
    $implib = @(Get-ChildItem -LiteralPath $build -Recurse -Filter 'zenohpico.lib' | Where-Object { $_.FullName -notmatch '\\CMakeFiles\\' })
    if ($dll.Count -ne 1 -or $implib.Count -ne 1) {
        Fail "the reference build left $($dll.Count) zenohpico.dll and $($implib.Count) zenohpico.lib under $build, not one of each"
    }
    Copy-Item -LiteralPath $dll[0].FullName -Destination $script:BinDir
    $on = Get-SwitchesOn (Read-Text (Join-Path $build 'include\zenoh-pico\config.h'))
    $refused = @($switches | Where-Object { $on.ContainsKey($_.Name) -ne ([int]$_.Value -ne 0) } |
                 ForEach-Object { $_.Name } | Sort-Object)
    # pico's headers are its source tree's with the config.h its CMake generated on top, as on Linux: a
    # quoted include is looked for beside the including header first, so the tree's own would win otherwise.
    $includeP = Join-Path $script:WorkDir 'include-P'
    if (Test-Path -LiteralPath $includeP) { Remove-Item -Recurse -Force -LiteralPath $includeP }
    Copy-Item -Recurse -LiteralPath (Join-Path $picoTree 'include') -Destination $includeP
    Copy-Item -Recurse -Force -Path (Join-Path $build 'include\*') -Destination $includeP

    # The probe against each arm with the same words. /MD: both libraries link the C runtime as a DLL. Arm W's
    # probe states the counts its roles hold (PERF_WZ_ARM, perf_probe.c), by the zext.h its package ships, and
    # arm B's by the zext.h of the package before.
    $cl = 'cl /nologo /std:c11 /experimental:c11atomics /O2 /MD /DZENOH_WINDOWS'
    $arms = @(
        @{ Arm = 'P'; Defines = ''; Include = $includeP; Libraries = @($implib[0].FullName); Dir = $script:BinDir },
        @{ Arm = 'W'; Defines = ' /DPERF_WZ_ARM'; Include = (Join-Path $top 'include'); Dir = $script:BinDir;
           Libraries = @(@($manifest.libraries) | ForEach-Object { Join-Path $top "release\lib\$_.lib" }) },
        @{ Arm = 'Wudp'; Defines = ' /DPERF_WZ_ARM'; Include = (Join-Path $udpTop 'include'); Dir = $script:UdpBinDir;
           Libraries = @(@($udpManifest.libraries) | ForEach-Object { Join-Path $udpTop "release\lib\$_.lib" }) }
    )
    if ($script:HasBase) {
        $arms += @{ Arm = 'B'; Defines = ' /DPERF_WZ_ARM'; Include = (Join-Path $base.Top 'include'); Dir = $script:BaseBinDir;
                    Libraries = @(@($base.Manifest.libraries) | ForEach-Object { Join-Path $base.Top "release\lib\$_.lib" }) }
        $arms += @{ Arm = 'Budp'; Defines = ' /DPERF_WZ_ARM'; Include = (Join-Path $baseUdp.Top 'include'); Dir = $script:BaseUdpBinDir;
                    Libraries = @(@($baseUdp.Manifest.libraries) | ForEach-Object { Join-Path $baseUdp.Top "release\lib\$_.lib" }) }
    }
    foreach ($arm in $arms) {
        $objects = Join-Path $script:WorkDir "obj-$($arm.Arm)"
        Reset-Directory $objects
        $libraries = ($arm.Libraries | ForEach-Object { $Q + $_ + $Q }) -join ' '
        $exe = Join-Path $arm.Dir "perf_probe_$($arm.Arm).exe"
        $line = $cl + $arm.Defines + ' /I' + $Q + $arm.Include + $Q + ' ' + $Q + $probeSource + $Q + ' ' + $libraries +
                ' ws2_32.lib psapi.lib /Fo:' + $Q + (Join-Path $objects 'perf_probe.obj') + $Q + ' /Fe:' + $Q + $exe + $Q
        $log = Join-Path $script:WorkDir "build-probe-$($arm.Arm).log"
        if ((Invoke-InVs "build-probe-$($arm.Arm)" @($line) $log) -ne 0) { Fail-WithLog "perf_probe against arm $($arm.Arm) did not build" $log }
    }

    # The toolchain, in the words the record gives it: cl's banner (it exits non-zero with no input) and CMake's.
    $versionLog = Join-Path $script:WorkDir 'toolchain.log'
    [void](Invoke-InVs 'toolchain' @(('"' + $cmakeExe + '" --version'), 'cl') $versionLog)
    $said = @((Read-Text $versionLog) -split "\r?\n")
    $compiler = @($said | Where-Object { $_ -match '^Microsoft \(R\) C/C\+\+' } | Select-Object -First 1)
    $maker = @($said | Where-Object { $_ -match '^cmake version' } | Select-Object -First 1)
    $record = [ordered]@{
        reference_pin = $script:PlanDoc.reference_pin
        reference_toolchain = ('{0}; {1}; generator {2} {3}' -f "$compiler".Trim(), "$maker".Trim(), $generatorName,
                               $script:PlanDoc.reference_cmake_platform)
        reference_switches = $script:PlanDoc.reference_switches
        reference_refused = $refused
        reference_cache = Get-CacheOptions (Read-Text (Join-Path $build 'CMakeCache.txt'))
        # build_normalization.py's rule (prefix maps and the commit's epoch in the C flags) is GCC's; MSVC takes
        # none of its words, so the reference here is built without it.
        reference_build_rule = 'none: the Linux build rule (build_normalization.py) has no MSVC counterpart'
        probe_compile = "$cl ws2_32.lib psapi.lib"
        wz_features = $script:PlanDoc.wz_features
        wz_udp_features = $script:PlanDoc.wz_udp_features
        wz_udp_package = $script:PlanDoc.udp_package
        wz_engine = $script:PlanDoc.wz_engine
        wz_stdlib = $script:PlanDoc.wz_stdlib
        wz_preset = $script:PlanDoc.wz_preset
        wz_package = $script:PlanDoc.package
        wz_base_features = $script:PlanDoc.wz_base_features
        wz_base_package = $script:PlanDoc.base_package
        wz_base_udp_package = $script:PlanDoc.base_udp_package
    }
    Write-Text (Join-Path $script:WorkDir 'reference.json') ($record | ConvertTo-Json -Depth 12)
    $pin = "$($script:PlanDoc.reference_pin)"
    Say ('reference zenoh-pico {0} as the same build ({1}); {2} switches set from the plan' -f
         $pin.Substring(0, [math]::Min(12, $pin.Length)), $record.reference_toolchain, $switches.Count)
    if ($refused.Count -gt 0) {
        Say "pico built $($refused -join ', ') otherwise than asked, so the two builds differ there (reference.json says so)"
    }
    Say "arm W: $($script:PlanDoc.package.name) on the $($script:PlanDoc.wz_engine) engine, $($script:PlanDoc.wz_stdlib)"
    if ($script:HasBase) {
        $before = "$($script:PlanDoc.base_package.commit)"
        Say ('arm B: {0}, the package before ({1})' -f $script:PlanDoc.base_package.name, $before.Substring(0, [math]::Min(12, $before.Length)))
    }
    if ($null -eq $script:PlanDoc.wz_preset) {
        Say ('arm W is not built as zenoh-pico''s preset (the package is of profile {0}; beyond it: {1}; short of it: {2}): the gate judges no row of this run against the table of the preset; its package is pico_windows_package.py --build OUT --preset zenoh-pico' -f
             $script:PlanDoc.package.profile, (@($script:PlanDoc.wz_beyond_preset) -join ', '), (@($script:PlanDoc.wz_short_of_preset) -join ', '))
    }
}

# -- the run ---------------------------------------------------------------------------------------------

function Get-DefaultGroupAdapter {
    $route = Get-NetRoute -DestinationPrefix '0.0.0.0/0' -ErrorAction SilentlyContinue | Sort-Object RouteMetric |
             Select-Object -First 1
    if ($null -eq $route) { return $null }
    return Get-NetAdapter -InterfaceIndex $route.ifIndex -ErrorAction SilentlyContinue
}

# Whether an arm forms the group: a short round trip of each arm on it, before the matrix. Both failing is
# the host's, which only this tells apart from an arm's own failure.
function Test-Group {
    $said = New-Object System.Collections.Generic.List[string]
    $formed = $false
    foreach ($arm in @('P', 'W')) {
        if ($null -ne (Get-NotApplicable $arm 'multicast')) { continue }
        $endpoints = Get-Endpoints 'multicast'
        $tag = "preflight-$arm-multicast"
        $server = Start-ProbeProcess "perf_probe_$arm.exe" 'pong' (@('-m', 'peer') + $endpoints.Server) 'server' $tag
        $client = $null
        try {
            Start-Sleep -Milliseconds ([int]([double]$script:PlanDoc.settle_s * 1000))
            $client = Start-ProbeProcess "perf_probe_$arm.exe" 'ping' (@('-m', 'peer') + $endpoints.Client +
                @('-s', '8', '-n', '200', '-w', '500', '-o', "$TimeoutMs")) 'client' $tag
            [void](Wait-Probe $client ([double]$script:PlanDoc.ready_s + 30))
        } finally {
            if ($null -ne $client) { Stop-Probe $client }
            Stop-Probe $server
        }
        $text = Read-Text $client.Out
        $ping = Get-Fields $text 'ping' $script:PlanDoc.line_keys.ping
        if ($null -ne $ping -and [long]$ping['round_trips'] -gt 0) { $formed = $true }
        $said.Add("arm $($arm): $(Get-LastWords $text)")
        Close-Probe $client
        Close-Probe $server
    }
    return @{ Formed = $formed; Said = ($said -join '; ') }
}

function Get-HostRecord {
    $version = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion'
    $cpu = (Get-ItemProperty 'HKLM:\HARDWARE\DESCRIPTION\System\CentralProcessor\0').ProcessorNameString
    $display = Get-Prop $version 'DisplayVersion'
    $kernel = '{0}.{1} ({2})' -f [Environment]::OSVersion.Version.ToString(3), (Get-Prop $version 'UBR'), $display
    return @{ Kernel = $kernel; Cpu = "$cpu".Trim() }
}

function Invoke-PlannedCell($spec, [bool]$again, [string]$log) {
    $cell = Invoke-MatrixCell $spec.Arm $spec.Transport $spec.Batching $spec.Workload $spec.Size $spec.Rep
    if ($again) { $cell['second_pass'] = $true }
    [System.IO.File]::AppendAllText($log, ($cell | ConvertTo-Json -Depth 12 -Compress) + $LF, $Utf8)
    if ($cell.Contains('why')) {
        $shown = $cell['why']
    } else {
        $shown = (@('cpu_ns_per_msg', 'msgs_per_s', 'rtt_p50_us', 'rtt_p99_us') |
                  Where-Object { $cell['figures'].Contains($_) -and $null -ne $cell['figures'][$_] } |
                  ForEach-Object { "$_ $(Format-Figure $cell['figures'][$_] 'G4')" }) -join ', '
    }
    $prefix = if ($again) { 'again ' } else { '' }
    $mode = if ($spec.Batching) { 'on' } else { 'off' }
    [Console]::Out.WriteLine("  $($prefix)r$($spec.Rep) $($spec.Arm) $($spec.Transport) batching=$mode $($spec.Workload) $($spec.Size) B: $($cell['status']): $shown")
    return $cell
}

# -- the counts -----------------------------------------------------------------------------------------

# The session the AFD provider is traced in; the kernel's events go to the kernel logger beside it.
$script:CountSession = 'WzPerfCount'

function Find-Xperf {
    if ($Xperf) {
        if (Test-Path -LiteralPath $Xperf) { return $Xperf }
        Fail "-Xperf names nothing ('$Xperf')"
    }
    $onPath = Get-Command xperf.exe -ErrorAction SilentlyContinue
    if ($onPath) { return $onPath.Path }
    $kit = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Windows Kits\10\Windows Performance Toolkit\xperf.exe'
    if (Test-Path -LiteralPath $kit) { return $kit }
    Fail "no xperf.exe on PATH or at $kit (the Windows Performance Toolkit); name one with -Xperf"
}

# xperf with $words, its output in one string; Fail with it when xperf refused.
function Invoke-Xperf([string]$xperfExe, [string[]]$words, [string]$doing) {
    # xperf says what it refused on stderr, which a stopping preference would turn into an exception first.
    $ErrorActionPreference = 'Continue'
    $said = (& $xperfExe @words 2>&1 | ForEach-Object { "$_" }) -join ' '
    if ($LASTEXITCODE -ne 0) { Fail "xperf could not $doing (exit $LASTEXITCODE; a trace needs an elevated shell): $said" }
    return $said
}

# Stop both sessions, whatever they hold: one a run that failed left running refuses every later start.
function Stop-CountTrace([string]$xperfExe) {
    $ErrorActionPreference = 'Continue'
    [void](& $xperfExe -stop $script:CountSession -stop 2>&1)
}

# A program's messages of its side over its life, read off its own lines, as COUNT_DIVISORS of perf_matrix.py
# names them by its role: @{ Key; Value }, the value $null when the program printed no line that carries it.
function Get-CountedMessages([string]$role, [string]$text) {
    $keys = $script:PlanDoc.line_keys
    switch ($role) {
        'sub' { $line = Get-Fields $text 'sub' $keys.sub_end; return @{ Key = 'received'; Value = $(if ($null -ne $line) { [long]$line['total'] }) } }
        'pub' { $line = Get-Fields $text 'pub' $keys.pub; return @{ Key = 'sent'; Value = $(if ($null -ne $line) { [long]$line['sent'] }) } }
        'pong' { $line = Get-Fields $text 'pong' $keys.pong; return @{ Key = 'answered'; Value = $(if ($null -ne $line) { [long]$line['answered'] }) } }
        default { $line = Get-Fields $text 'ping' $keys.ping; return @{ Key = 'round_trips'; Value = $(if ($null -ne $line) { [long]$line['all_round_trips'] }) } }
    }
}

# A table of counts by name as an ordered one, the most first.
function Get-SortedCounts($table) {
    $out = [ordered]@{}
    $sorted = @($table.GetEnumerator() | Sort-Object -Property @{ Expression = { $_.Value }; Descending = $true },
                                                         @{ Expression = { $_.Key } })
    foreach ($entry in $sorted) { $out[$entry.Key] = $entry.Value }
    return $out
}

# One cell traced and counted (-Mode count): the kernel's system-call and thread events and the Winsock AFD
# provider's, from before its programs start to after they end, merged and listed by xperf; each program's
# counts and the messages of its side are a line of $path, a cell lost is one line saying why. The cell runs
# once, with no check of the pinned CPUs: the trace's own writing is on them, and a count times nothing.
function Invoke-CountedCell([string]$xperfExe, $spec, [string]$path) {
    $cell = [ordered]@{ schema = $script:PlanDoc.counts_schema; arm = $spec.Arm; transport = $spec.Transport;
                        batching = $spec.Batching; workload = $spec.Workload; size = $spec.Size }
    if ($null -ne (Get-NotApplicable $spec.Arm $spec.Transport)) { return }
    $mark = if ($spec.Batching) { 'b' } else { 'n' }
    $tag = "count-$($spec.Arm)-$($spec.Transport)-$mark-$($spec.Workload)-$($spec.Size)"
    $base = Join-Path $script:RunDir $tag
    Stop-CountTrace $xperfExe
    [void](Invoke-Xperf $xperfExe @('-on', 'PROC_THREAD+LOADER+SYSCALL', '-BufferSize', '1024', '-MinBuffers', '256',
        '-MaxBuffers', '1024', '-f', "$base.kernel.etl", '-start', $script:CountSession, '-on', 'Microsoft-Windows-Winsock-AFD',
        '-BufferSize', '1024', '-MinBuffers', '64', '-MaxBuffers', '512', '-f', "$base.afd.etl") 'start the trace')
    try {
        $result = Invoke-CellOnce (Get-ProbeBinary $spec.Arm $spec.Transport) $spec.Transport $spec.Batching $spec.Workload $spec.Size $tag
    } finally {
        Stop-CountTrace $xperfExe
    }
    [void](Invoke-Xperf $xperfExe @('-merge', "$base.kernel.etl", "$base.afd.etl", "$base.etl") 'merge the trace')
    [void](Invoke-Xperf $xperfExe @('-i', "$base.etl", '-o', "$base.csv", '-a', 'dumper') 'list the trace')
    Remove-Item -LiteralPath "$base.kernel.etl", "$base.afd.etl" -ErrorAction SilentlyContinue
    $lines = New-Object System.Collections.Generic.List[string]
    if ($result.ContainsKey('Lost')) {
        $lost = [ordered]@{}
        foreach ($entry in $cell.GetEnumerator()) { $lost[$entry.Key] = $entry.Value }
        $lost['status'] = 'lost'
        $lost['why'] = $result.Lost
        $lines.Add(($lost | ConvertTo-Json -Depth 6 -Compress))
    } else {
        $pids = [int[]]@($result.Probes | ForEach-Object { $_.Pid })
        $counts = [WzPerfNative]::CountListing("$base.csv", $pids)
        foreach ($probe in $result.Probes) {
            $count = $counts[[int]$probe.Pid]
            $messages = Get-CountedMessages $probe.Role (Read-Text $probe.Out)
            $line = [ordered]@{}
            foreach ($entry in $cell.GetEnumerator()) { $line[$entry.Key] = $entry.Value }
            $line['status'] = 'counted'
            $line['role'] = $probe.Role
            $line['pid'] = $probe.Pid
            $line[$messages.Key] = $messages.Value
            $line['syscalls'] = $count.Syscalls
            $line['services'] = Get-SortedCounts $count.Services
            $line['afd'] = Get-SortedCounts $count.Afd
            $lines.Add(($line | ConvertTo-Json -Depth 6 -Compress))
        }
    }
    # The listing is many times the trace's size; the merged trace stays, for a reading in WPA.
    Remove-Item -LiteralPath "$base.csv" -ErrorAction SilentlyContinue
    foreach ($text in $lines) { [System.IO.File]::AppendAllText($path, $text + $LF, $Utf8) }
    $state = if ($result.ContainsKey('Lost')) { "lost: $($result.Lost)" } else { "$($lines.Count) program(s) counted" }
    $batched = if ($spec.Batching) { 'on' } else { 'off' }
    [Console]::Out.WriteLine("  count $($spec.Arm) $($spec.Transport) batching=$batched $($spec.Workload) $($spec.Size) B: $state")
}

function Invoke-Run {
    $reference = Join-Path $script:WorkDir 'reference.json'
    if (-not (Test-Path -LiteralPath $reference)) { Fail "$reference is not there: run -Mode build first" }
    $builds = Get-Content -Raw -LiteralPath $reference | ConvertFrom-Json
    foreach ($arm in @('P', 'W')) {
        if (-not (Test-Path -LiteralPath (Join-Path $script:BinDir "perf_probe_$arm.exe"))) { Fail "$script:BinDir lacks perf_probe_$arm.exe" }
    }
    $udpProbe = Join-Path $script:BinDir (Get-ProbeBinary 'W' 'udp')
    if (-not (Test-Path -LiteralPath $udpProbe)) { Fail "$udpProbe is not there: run -Mode build first" }
    if ($script:HasBase) {
        foreach ($transport in @('tcp', 'udp')) {
            $baseProbe = Join-Path $script:BinDir (Get-ProbeBinary 'B' $transport)
            if (-not (Test-Path -LiteralPath $baseProbe)) { Fail "$baseProbe is not there: run -Mode build with -BasePackage and -BaseUdpPackage first" }
        }
        # What build left in -Work is arm B of the plan it was given; a run reads it against this plan's.
        $built = Get-Prop (Get-Prop $builds 'wz_base_package') 'sha256'
        if ($built -ne $script:PlanDoc.base_package.sha256) {
            Fail "arm B in $script:WorkDir was built from a package before that is not the plan's (sha256 $built, the plan's $($script:PlanDoc.base_package.sha256)): run -Mode build with this plan"
        }
    }
    $known = @('P', 'W', 'B')
    $arms = @($script:PlanDoc.arms)
    $strange = @($arms | Where-Object { $known -notcontains $_ })
    if ($arms.Count -lt 2 -or $strange.Count -gt 0) { Fail "the plan names the arms '$($arms -join ', ')', and this runner runs P and W, and B with them when the plan carries the package before" }
    $transportList = Get-Words $Transports
    $workloadList = Get-Words $Workloads
    $batchings = Get-Words $Batching
    # Get-Words hands its list back as one object (the unary comma), so the pipeline would see the array.
$sizeList = @(foreach ($w in (Get-Words $Sizes)) { [int]$w })
    $unknown = @($transportList | Where-Object { @($script:PlanDoc.transports) -notcontains $_ }) +
               @($workloadList | Where-Object { @($script:PlanDoc.workloads) -notcontains $_ }) +
               @($batchings | Where-Object { @('off', 'on') -notcontains $_ })
    if ($unknown.Count -gt 0 -or $transportList.Count -eq 0 -or $workloadList.Count -eq 0 -or $batchings.Count -eq 0 -or
        $sizeList.Count -eq 0) {
        [Console]::Out.WriteLine("perf-matrix-windows: unknown or empty selection $($unknown -join ', ')")
        exit 64
    }
    if (($sizeList | Measure-Object -Minimum).Minimum -lt 8) {
        [Console]::Out.WriteLine("perf-matrix-windows: a payload is at least 8 bytes (the round trip's sequence number)")
        exit 64
    }
    $notMeasured = [ordered]@{}
    foreach ($transport in $transportList) {
        $why = Get-Prop $script:PlanDoc.not_run $transport
        if ($null -ne $why) { $notMeasured[$transport] = $why }
    }
    $transportList = @($transportList | Where-Object { -not $notMeasured.Contains($_) })

    $client = Get-CpuList $ClientCpus
    $server = Get-CpuList $ServerCpus
    $shared = @($client | Where-Object { $server -contains $_ })
    if ($shared.Count -gt 0) { Fail "the client side and the server side share CPU(s) $($shared -join ',')" }
    $count = [Environment]::ProcessorCount
    # A 32-bit program runs on the first 32 CPUs alone: its affinity mask is a 32-bit word.
    $widest = if ($script:PlanDoc.wz_arch -eq 'x86') { 32 } else { 64 }
    $beyond = @(@($client) + @($server) | Where-Object { $_ -ge $count -or $_ -ge $widest })
    if ($beyond.Count -gt 0) { Fail "CPU(s) $($beyond -join ',') are not among the $([math]::Min($count, $widest)) this host runs a $($script:PlanDoc.wz_arch) program on" }
    $script:ClientMask = Get-Mask $client
    $script:ServerMask = Get-Mask $server
    $script:PinnedCpus = @(@($client) + @($server) | Sort-Object -Unique)
    # The runner itself (this PowerShell, its timers and the output it reads) runs off the cell's CPUs:
    # on them it was counted as their foreign use. A host with no CPU left beside the pinned ones keeps it.
    $rest = [uint64]0
    for ($cpu = 0; $cpu -lt [math]::Min($count, 63); $cpu++) {
        if ($script:PinnedCpus -notcontains $cpu) { $rest = $rest -bor ([uint64]1 -shl $cpu) }
    }
    if ($rest -ne 0) { [System.Diagnostics.Process]::GetCurrentProcess().ProcessorAffinity = [IntPtr][int64]$rest }
    $coreOf = [WzPerfNative]::CoreOf()
    $cores = [ordered]@{}
    foreach ($cpu in $script:PinnedCpus) { $cores["$cpu"] = $coreOf[$cpu] }

    $script:RunDir = Join-Path $script:WorkDir ('runs\windows-' + (Get-UtcText 'yyyyMMdd\THHmmss'))
    [void](New-Item -ItemType Directory -Path $script:RunDir)
    $groupRecord = $null
    $started = Get-UtcText "yyyy-MM-dd'T'HH:mm:ss'Z'"
    try {
        if ($transportList -contains 'multicast') {
            if ($GroupInterface) {
                $adapter = Get-NetAdapter -ErrorAction SilentlyContinue | Where-Object { $_.InterfaceGuid -eq $GroupInterface } |
                           Select-Object -First 1
            } else {
                $adapter = Get-DefaultGroupAdapter
            }
            if ($null -eq $adapter) {
                $notMeasured['multicast'] = 'no adapter to join the group on: the host has no default route, and -GroupInterface names none'
            } else {
                $script:GroupGuid = $adapter.InterfaceGuid
                $groupRecord = [ordered]@{ guid = $adapter.InterfaceGuid; adapter = $adapter.InterfaceDescription }
                $group = Test-Group
                if (-not $group.Formed) {
                    $notMeasured['multicast'] = ('neither arm formed the group {0} on the adapter {1} in a short round trip ' +
                        '({2}): the host does not carry a group to its own members there, by its adapter or by a firewall ' +
                        'that drops the datagrams; no firewall rule was read or changed') -f $script:PlanDoc.group,
                        $adapter.InterfaceDescription, $group.Said
                }
            }
            if ($notMeasured.Contains('multicast')) { $transportList = @($transportList | Where-Object { $_ -ne 'multicast' }) }
        }
        foreach ($entry in $notMeasured.GetEnumerator()) { Say "$($entry.Key) NOT-MEASURED: $($entry.Value)" }
        if ($transportList.Count -eq 0) { Fail 'no transport is left to measure' }

        $hostRecord = Get-HostRecord
        $resolution = Get-TimerResolution
        $repsRun = if ($Mode -eq 'count') { 1 } elseif ($Sequential) { [int]$script:PlanDoc.sequential.max_reps } else { $Reps }
        # A measured lane's run reads its host quiet before its first cell and measures nothing on one that is not.
        $hostQuiet = $null
        if ($Mode -ne 'count') {
            $hostQuiet = Get-HostQuiet
            Say ('host {0}: the pinned CPUs idle for {1} s, the busiest {2:F3}% (limit {3:F3}%)' -f
                 $(if ($hostQuiet.quiet) { 'quiet' } else { 'NOT quiet' }), $hostQuiet.seconds,
                 ($hostQuiet.busy_share_max * 100), ($hostQuiet.limit * 100))
            if ($Sequential -and -not $hostQuiet.quiet) {
                Fail "the host is not quiet: a pinned CPU was busy $('{0:F3}' -f ($hostQuiet.busy_share_max * 100))% with nothing of the run on it; a measured lane measures nothing on it"
            }
        }
        $record = [ordered]@{
            tree = $script:PlanDoc.tree; tree_dirty = $script:PlanDoc.tree_dirty
            host = $env:COMPUTERNAME; kernel = $hostRecord.Kernel; cpu = $hostRecord.Cpu; threads = $count
            cc = ($builds.reference_toolchain -split '; ')[0]; rustc = $script:PlanDoc.package.rustc
            client_cpus = $ClientCpus; server_cpus = $ServerCpus; reps = $repsRun; sizes = $Sizes; pings = $Pings
            warmup_ms = $WarmupMs; window_s = $WindowS; timeout_ms = $TimeoutMs
            foreign_limit = $script:PlanDoc.foreign_limit
            platform = $script:PlanDoc.platform
            builds = $builds
            engine = $builds.wz_engine
            stdlib = $builds.wz_stdlib
            preset = $builds.wz_preset
            base_package = Get-Prop $builds 'wz_base_package'
            external = [ordered]@{ status = 'not-measured'; why = 'arm X, an external library of the pico API, is run by the Linux runner alone' }
            not_measured = $notMeasured
            group_interface = $groupRecord
            cores = $cores
            timer_resolution_us = $(if ($null -ne $resolution) { $resolution.Current })
            timer_resolution_finest_us = $(if ($null -ne $resolution) { $resolution.Finest })
            timer_resolution_coarsest_us = $(if ($null -ne $resolution) { $resolution.Coarsest })
            power_plan = Get-PowerPlan
            started = $started
            host_quiet = $hostQuiet
        }
        if ($Sequential) { $record['sequential'] = $script:PlanDoc.sequential }
        # Each repetition starts one arm later than the one before (P W, W P with two arms; P W B, W B P, B P W
        # with three), so over as many repetitions as there are arms each arm runs in each place once, and a
        # drift of the host over a repetition falls on all alike.
        $schedule = New-Object System.Collections.ArrayList
        for ($rep = 1; $rep -le $repsRun; $rep++) {
            $order = @(for ($place = 0; $place -lt $arms.Count; $place++) { $arms[($place + $rep - 1) % $arms.Count] })
            foreach ($transport in $transportList) { foreach ($batching in $batchings) { foreach ($size in $sizeList) {
                foreach ($workload in $workloadList) {
                    foreach ($arm in $order) {
                        [void]$schedule.Add(@{ Rep = $rep; Transport = $transport; Batching = ($batching -eq 'on'); Size = $size;
                                           Workload = $workload; Arm = $arm })
                    }
                }
            } } }
        }
        Say ('timer resolution {0} us (finest {1}, coarsest {2}); {3}' -f (Format-Figure $record.timer_resolution_us 'F1'),
             (Format-Figure $record.timer_resolution_finest_us 'F1'), (Format-Figure $record.timer_resolution_coarsest_us 'F1'),
             $record.power_plan)
        if ($Mode -eq 'count') {
            $xperfExe = Find-Xperf
            $countsPath = Join-Path $script:RunDir 'counts.jsonl'
            Write-Text $countsPath ''
            foreach ($spec in $schedule) { Invoke-CountedCell $xperfExe $spec $countsPath }
            $record['finished'] = Get-UtcText "yyyy-MM-dd'T'HH:mm:ss'Z'"
            Write-Text (Join-Path $script:RunDir 'record.json') (($record | ConvertTo-Json -Depth 12) + $LF)
            Say "$countsPath; divide it a message with perf_matrix.py windows-counts"
            return
        }
        Say ('{0} repetition(s) of {1} x batching {2} x {3} x {4} B, arms {9}; client side on {5}, server side on {6}; arm W on the {7} engine, {8}' -f
             $repsRun, ($transportList -join ', '), ($batchings -join ', '), ($workloadList -join ', '), ($sizeList -join ', '),
             $ClientCpus, $ServerCpus, $record.engine, $record.stdlib, ($arms -join ', '))
        $log = Join-Path $script:RunDir 'cells.jsonl'
        Write-Text $log ''
        $cells = New-Object System.Collections.ArrayList
        if ($Sequential) {
            # Repetition by repetition, each cell until its sequential test lets it stop (Test-CellStops), so the
            # cells a run carries are those 'perf_matrix.py --gate --measured-lane' finds it stopped at. A cell the
            # host disturbed is run once more within its repetition, before the cells are read for a verdict.
            $rules = $script:PlanDoc.sequential
            $open = New-Object System.Collections.ArrayList
            foreach ($spec in $schedule) { if ($spec.Rep -eq 1 -and $spec.Arm -eq $arms[0]) { [void]$open.Add($spec) } }
            for ($rep = 1; $rep -le $repsRun -and $open.Count -gt 0; $rep++) {
                $round = @($schedule | Where-Object { $_.Rep -eq $rep -and (Test-OpenCell $open $_) })
                $first = $cells.Count
                foreach ($spec in $round) { [void]$cells.Add((Invoke-PlannedCell $spec $false $log)) }
                for ($i = 0; $i -lt $round.Count; $i++) {
                    $cell = $cells[$first + $i]
                    if ($cell['status'] -eq 'lost' -and $cell.Contains('disturbed')) { $cells[$first + $i] = Invoke-PlannedCell $round[$i] $true $log }
                }
                if ($rep -ge [int]$rules.min_reps) {
                    $stopped = @($open | Where-Object { Test-CellStops $cells $_ $rules })
                    foreach ($spec in $stopped) { $open.Remove($spec) }
                    Say "repetition $($rep): $($stopped.Count) cell(s) stopped, $($open.Count) left"
                }
            }
        } else {
            foreach ($spec in $schedule) { [void]$cells.Add((Invoke-PlannedCell $spec $false $log)) }
            # A host is busy in stretches: a cell disturbed in every run of its first turn is run once more at the
            # end, and the later result is the cell's.
            $deferred = @(for ($i = 0; $i -lt $cells.Count; $i++) {
                if ($cells[$i]['status'] -eq 'lost' -and $cells[$i].Contains('disturbed')) { $i }
            })
            if ($deferred.Count -gt 0) { Say "$($deferred.Count) cell(s) were disturbed by the host; one more pass over them" }
            foreach ($index in $deferred) { $cells[$index] = Invoke-PlannedCell $schedule[$index] $true $log }
        }
    } finally {
        Stop-Live
    }
    $record['finished'] = Get-UtcText "yyyy-MM-dd'T'HH:mm:ss'Z'"
    $rows = Get-Summary $cells
    $doc = [ordered]@{ schema = $script:PlanDoc.schema_of_result; record = $record; metrics = $script:PlanDoc.metrics;
                       cells = $cells; summary = $rows }
    Write-Text (Join-Path $script:RunDir 'perf.json') (($doc | ConvertTo-Json -Depth 12) + $LF)
    Write-Text (Join-Path $script:RunDir 'report.txt') (((Get-ReportLines $rows) -join $LF) + $LF)
    $measured = @($cells | Where-Object { $_['status'] -eq 'measured' }).Count
    $lost = @($cells | Where-Object { $_['status'] -eq 'lost' }).Count
    $na = @($cells | Where-Object { $_['status'] -eq 'not-applicable' }).Count
    Say "$measured measured, $lost lost, $na not applicable; $(Join-Path $script:RunDir 'perf.json')"
}

# -- a measured lane ------------------------------------------------------------------------------------

# The pinned CPUs read idle before the first cell, nothing of the run on them: the most any of them was busy (kernel
# less idle, interrupts and DPCs, plus user, as a cell's foreign use is read) and the most its interrupts and DPCs
# took, over the plan's quiet seconds. The host is quiet when no CPU was busier than the foreign-use limit a cell is
# held to.
function Get-HostQuiet {
    $seconds = [double]$script:PlanDoc.sequential.quiet_s
    $first = [WzPerfNative]::Sample()
    Start-Sleep -Milliseconds ([int]($seconds * 1000))
    $second = [WzPerfNative]::Sample()
    $most = 0.0
    $irq = 0.0
    foreach ($cpu in $script:PinnedCpus) {
        $whole = $second[1][$cpu] - $first[1][$cpu]
        $share = if ($whole -gt 0) { ($second[0][$cpu] - $first[0][$cpu]) / $whole } else { 1.0 }
        $irqShare = if ($whole -gt 0) { ($second[2][$cpu] - $first[2][$cpu]) / $whole } else { 1.0 }
        $most = [math]::Max($most, $share)
        $irq = [math]::Max($irq, $irqShare)
    }
    $limit = [double]$script:PlanDoc.foreign_limit
    return [ordered]@{ seconds = $seconds; cpus = ($script:PinnedCpus -join ','); busy_share_max = $most
                       irq_share_max = $irq; limit = $limit; quiet = ($most -le $limit) }
}

# Whether the spec is of a cell still open: one of `$open` has its transport, batching, workload and size.
function Test-OpenCell($open, $spec) {
    foreach ($cell in $open) {
        if ($cell.Transport -eq $spec.Transport -and $cell.Batching -eq $spec.Batching -and $cell.Workload -eq $spec.Workload -and
            $cell.Size -eq $spec.Size) { return $true }
    }
    return $false
}

# sequential_stops of perf_matrix.py for one cell, over the repetitions run so far: whether its sequential test lets
# it stop. A cell where arm W or P is not applicable, or that holds no figure, is no pair and stops at once; any other
# stops once, for every figure the plan holds of its workload, the two tests on the pairs of arm W and P in one
# repetition (W the costlier, P the costlier; Wald's bounds of the plan's alpha and beta, its theta1) have each
# reached a verdict. A test stops counting at its verdict, as sequential_rates.PairTest does.
function Test-CellStops($cells, $spec, $rules) {
    $wz = @{}
    $ref = @{}
    $last = 0
    foreach ($cell in $cells) {
        if ($cell['transport'] -ne $spec.Transport -or $cell['batching'] -ne $spec.Batching -or
            $cell['workload'] -ne $spec.Workload -or $cell['size'] -ne $spec.Size) { continue }
        $last = [math]::Max($last, [int]$cell['rep'])
        if (@('W', 'P') -notcontains $cell['arm']) { continue }
        if ($cell['status'] -eq 'not-applicable') { return $true }
        if ($cell['status'] -ne 'measured') { continue }
        if ($cell['arm'] -eq 'W') { $wz[[int]$cell['rep']] = $cell['figures'] } else { $ref[[int]$cell['rep']] = $cell['figures'] }
    }
    $held = @(Get-Prop $rules.held $spec.Workload | Where-Object { $null -ne $_ })
    if ($held.Count -eq 0) { return $true }
    $upper = [math]::Log((1.0 - [double]$rules.beta) / [double]$rules.alpha)
    $lower = [math]::Log([double]$rules.beta / (1.0 - [double]$rules.alpha))
    $toward = [math]::Log(2.0 * [double]$rules.theta1)
    $away = [math]::Log(2.0 * (1.0 - [double]$rules.theta1))
    foreach ($metric in $held) {
        $lowerIsBetter = (Get-Prop $script:PlanDoc.metrics $metric) -eq 'lower'
        $costlier = 0.0
        $cheaper = 0.0
        for ($rep = 1; $rep -le $last; $rep++) {
            if (-not ($wz.ContainsKey($rep) -and $ref.ContainsKey($rep))) { continue }
            $a = $wz[$rep][$metric]
            $b = $ref[$rep][$metric]
            if (-not ((Test-Number $a) -and (Test-Number $b))) { continue }
            $a = [double]$a
            $b = [double]$b
            if ($a -le 0 -or $b -le 0 -or $a -eq $b) { continue }
            $wzCostlier = if ($lowerIsBetter) { $a -gt $b } else { $a -lt $b }
            if ($costlier -lt $upper -and $costlier -gt $lower) { $costlier += $(if ($wzCostlier) { $toward } else { $away }) }
            if ($cheaper -lt $upper -and $cheaper -gt $lower) { $cheaper += $(if ($wzCostlier) { $away } else { $toward }) }
        }
        $decided = { param($sum) $sum -ge $upper -or $sum -le $lower }
        if (-not ((& $decided $costlier) -and (& $decided $cheaper))) { return $false }
    }
    return $true
}

# -- idle CPUs -------------------------------------------------------------------------------------------

function Invoke-IdleCpus {
    $first = [WzPerfNative]::Sample()
    Start-Sleep -Milliseconds ([int]($IdleSeconds * 1000))
    $second = [WzPerfNative]::Sample()
    $coreOf = [WzPerfNative]::CoreOf()
    $busy = @{}
    for ($cpu = 0; $cpu -lt $second[0].Count; $cpu++) {
        $whole = $second[1][$cpu] - $first[1][$cpu]
        $busy[$cpu] = if ($whole -gt 0) { ($second[0][$cpu] - $first[0][$cpu]) / $whole } else { 1.0 }
        [Console]::Out.WriteLine(('  cpu{0,-3} core {1,-3} busy {2,5:F1}%' -f $cpu, $coreOf[$cpu], ($busy[$cpu] * 100)))
    }
    # Windows has no /sys for scripts/host-bench/cpu_layout.py: whole cores, a core as busy as its busiest CPU,
    # the least busy first.
    $cores = @{}
    foreach ($cpu in @($busy.Keys)) {
        $core = $coreOf[$cpu]
        if ($core -lt 0) { continue }
        if (-not $cores.ContainsKey($core)) { $cores[$core] = New-Object System.Collections.Generic.List[int] }
        $cores[$core].Add($cpu)
    }
    $ranked = New-Object System.Collections.ArrayList
    $byBusy = @($cores.Values | Sort-Object @{ Expression = { ($_ | ForEach-Object { $busy[$_] } | Measure-Object -Maximum).Maximum } },
                                             @{ Expression = { ($_ | Measure-Object -Minimum).Minimum } })
    foreach ($entry in $byBusy) { [void]$ranked.Add($entry) }
    $sides = New-Object System.Collections.Generic.List[string]
    for ($s = 0; $s -lt 2; $s++) {
        $side = New-Object System.Collections.Generic.List[int]
        while ($ranked.Count -gt 0 -and $side.Count -lt $PerSide) {
            foreach ($cpu in $ranked[0]) { $side.Add($cpu) }
            $ranked.RemoveAt(0)
        }
        if ($side.Count -lt $PerSide) {
            [Console]::Out.WriteLine("perf-matrix-windows: this host has too few cores for two sides of $PerSide CPUs")
            exit 1
        }
        $sides.Add((@($side | Sort-Object) -join ','))
    }
    [Console]::Out.WriteLine("-ClientCpus $($sides[0]) -ServerCpus $($sides[1])")
}

# -- the modes -------------------------------------------------------------------------------------------

if ($Mode -eq 'idle-cpus') {
    Invoke-IdleCpus
    exit 0
}
if (-not $Plan -or -not (Test-Path -LiteralPath $Plan)) { Fail "-Plan names no plan ('$Plan'); make one with perf_matrix.py windows-plan" }
if (-not $Work) { Fail '-Work names no directory' }
$script:PlanDoc = Get-Content -Raw -LiteralPath $Plan | ConvertFrom-Json
if ($script:PlanDoc.schema -ne 'wz-pico-perf-windows-plan/9') { Fail "$Plan is not a plan of schema wz-pico-perf-windows-plan/9; make it again with perf_matrix.py windows-plan" }
if (-not (Test-Path -LiteralPath $Work)) { [void](New-Item -ItemType Directory -Path $Work) }
$script:WorkDir = (Resolve-Path -LiteralPath $Work).Path
$script:BinDir = Join-Path $script:WorkDir 'bin'
$script:UdpBinDir = Join-Path $script:BinDir 'udp'
$script:BaseBinDir = Join-Path $script:BinDir 'base'
$script:BaseUdpBinDir = Join-Path $script:BaseBinDir 'udp'
$script:HasBase = ($null -ne (Get-Prop $script:PlanDoc 'base_package'))
if ($Mode -eq 'all' -or $Mode -eq 'build') { Invoke-Build }
if ($Mode -eq 'all' -or $Mode -eq 'run' -or $Mode -eq 'count') { Invoke-Run }
exit 0
