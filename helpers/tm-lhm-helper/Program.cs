// Crash-isolated LibreHardwareMonitor sensor bridge for TrafficMonitor.
// Targets Windows built-in .NET Framework 4.7.2+ (no extra .NET runtime required).
// Communicates via newline-delimited JSON over stdin/stdout pipes and exits cleanly on stdin EOF.

using System;
using System.Collections.Generic;
using System.Globalization;
using System.IO;
using System.Reflection;
using System.Security.Principal;
using System.Text;
using LibreHardwareMonitor.Hardware;

namespace TmLhmHelper
{
    internal sealed class UpdateVisitor : IVisitor
    {
        public void VisitComputer(IComputer computer)
        {
            try { computer.Traverse(this); } catch { }
        }

        public void VisitHardware(IHardware hardware)
        {
            try { hardware.Update(); } catch { }
            if (hardware.SubHardware != null)
            {
                foreach (IHardware sub in hardware.SubHardware)
                {
                    try { sub.Update(); } catch { }
                    try { sub.Accept(this); } catch { }
                }
            }
        }

        public void VisitSensor(ISensor sensor) { }
        public void VisitParameter(IParameter parameter) { }
    }

    internal static class Program
    {
        private static readonly List<string> SearchDirs = new List<string>();

        private static int Main(string[] args)
        {
            Console.InputEncoding = new UTF8Encoding(false);
            Console.OutputEncoding = new UTF8Encoding(false);

            string baseDir = AppDomain.CurrentDomain.BaseDirectory;
            if (!string.IsNullOrEmpty(baseDir)) SearchDirs.Add(baseDir);

            for (int i = 0; i < args.Length; i++)
            {
                if (string.Equals(args[i], "--lhm-dir", StringComparison.OrdinalIgnoreCase) && i + 1 < args.Length)
                {
                    SearchDirs.Add(args[++i]);
                }
            }

            string appData = Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData);
            if (!string.IsNullOrEmpty(appData))
            {
                SearchDirs.Add(Path.Combine(appData, "rustyfiles-traffic-monitor"));
                SearchDirs.Add(Path.Combine(appData, "TrafficMonitor"));
            }
            string customDir = Environment.GetEnvironmentVariable("TRAFFICMONITOR_LHM_DIR");
            if (!string.IsNullOrEmpty(customDir))
            {
                SearchDirs.Add(customDir);
            }

            AppDomain.CurrentDomain.AssemblyResolve += ResolveAssembly;

            try
            {
                RunLoop();
                return 0;
            }
            catch (Exception ex)
            {
                try
                {
                    Console.WriteLine("{\"error\":" + JsonStr(ex.Message) + "}");
                    Console.Out.Flush();
                }
                catch { }
                return 1;
            }
        }

        private static Assembly ResolveAssembly(object sender, ResolveEventArgs args)
        {
            string shortName = new AssemblyName(args.Name).Name;
            if (string.IsNullOrEmpty(shortName)) return null;
            string dllName = shortName + ".dll";
            foreach (string dir in SearchDirs)
            {
                try
                {
                    if (string.IsNullOrEmpty(dir)) continue;
                    string candidate = Path.Combine(dir, dllName);
                    if (File.Exists(candidate))
                    {
                        return Assembly.LoadFrom(candidate);
                    }
                }
                catch { }
            }
            return null;
        }

        private static void RunLoop()
        {
            string version = "LibreHardwareMonitor";
            try
            {
                Assembly asm = typeof(Computer).Assembly;
                Version v = asm.GetName().Version;
                if (v != null)
                {
                    version = string.Format(CultureInfo.InvariantCulture, "LibreHardwareMonitor {0}.{1}.{2}", v.Major, v.Minor, v.Build);
                }
            }
            catch { }

            bool elevated = IsElevated();
            Computer computer = new Computer
            {
                IsCpuEnabled = false,
                IsGpuEnabled = false,
                IsStorageEnabled = false,
                IsMotherboardEnabled = false,
                IsMemoryEnabled = false,
                IsNetworkEnabled = false,
                IsControllerEnabled = false
            };

            UpdateVisitor visitor = new UpdateVisitor();
            bool opened = false;
            bool curCpu = false, curGpu = false, curHdd = false, curMbd = false;

            try
            {
                string line;
                while ((line = Console.ReadLine()) != null)
                {
                    line = line.Trim();
                    if (line.Length == 0) continue;
                    if (string.Equals(line, "quit", StringComparison.OrdinalIgnoreCase)) break;

                    bool wantCpu = ParseBool(line, "cpu", curCpu);
                    bool wantGpu = ParseBool(line, "gpu", curGpu);
                    bool wantHdd = ParseBool(line, "hdd", curHdd);
                    bool wantMbd = ParseBool(line, "mbd", curMbd);

                    if (!opened)
                    {
                        computer.IsCpuEnabled = wantCpu;
                        computer.IsGpuEnabled = wantGpu;
                        computer.IsStorageEnabled = wantHdd;
                        computer.IsMotherboardEnabled = wantMbd;
                        computer.Open();
                        opened = true;
                        curCpu = wantCpu;
                        curGpu = wantGpu;
                        curHdd = wantHdd;
                        curMbd = wantMbd;
                    }
                    else
                    {
                        if (wantCpu != curCpu) { computer.IsCpuEnabled = wantCpu; curCpu = wantCpu; }
                        if (wantGpu != curGpu) { computer.IsGpuEnabled = wantGpu; curGpu = wantGpu; }
                        if (wantHdd != curHdd) { computer.IsStorageEnabled = wantHdd; curHdd = wantHdd; }
                        if (wantMbd != curMbd) { computer.IsMotherboardEnabled = wantMbd; curMbd = wantMbd; }
                    }

                    computer.Accept(visitor);
                    string json = BuildSnapshotJson(computer, version, elevated);
                    Console.WriteLine(json);
                    Console.Out.Flush();
                }
            }
            finally
            {
                if (opened)
                {
                    try { computer.Close(); } catch { }
                }
            }
        }

        private static string BuildSnapshotJson(Computer computer, string backend, bool elevated)
        {
            var cpuTemps = new List<KeyValuePair<string, float>>();
            var gpuNvidiaTemps = new List<KeyValuePair<string, float>>();
            var gpuAmdTemps = new List<KeyValuePair<string, float>>();
            var gpuIntelTemps = new List<KeyValuePair<string, float>>();
            var hddTemps = new List<KeyValuePair<string, float>>();
            var hddUsage = new List<KeyValuePair<string, float>>();
            var mbdTemps = new List<KeyValuePair<string, float>>();

            float cpuFreqGhz = -1f;
            float cpuUsage = -1f;
            float gpuNvidiaUsage = -1f;
            float gpuAmdUsage = -1f;
            float gpuIntelUsage = -1f;

            foreach (IHardware hw in computer.Hardware)
            {
                try
                {
                    switch (hw.HardwareType)
                    {
                        case HardwareType.Cpu:
                            CollectCpu(hw, cpuTemps, ref cpuFreqGhz, ref cpuUsage);
                            break;
                        case HardwareType.GpuNvidia:
                            CollectGpu(hw, gpuNvidiaTemps, ref gpuNvidiaUsage);
                            break;
                        case HardwareType.GpuAmd:
                            CollectGpu(hw, gpuAmdTemps, ref gpuAmdUsage);
                            break;
                        case HardwareType.GpuIntel:
                            CollectGpu(hw, gpuIntelTemps, ref gpuIntelUsage);
                            break;
                        case HardwareType.Storage:
                            CollectStorage(hw, hddTemps, hddUsage);
                            break;
                        case HardwareType.Motherboard:
                            CollectMotherboard(hw, mbdTemps);
                            break;
                    }
                }
                catch { }
            }

            var gpuTemps = new List<KeyValuePair<string, float>>();
            gpuTemps.AddRange(gpuNvidiaTemps);
            gpuTemps.AddRange(gpuAmdTemps);
            gpuTemps.AddRange(gpuIntelTemps);

            float gpuUsage = gpuNvidiaUsage >= 0f ? gpuNvidiaUsage
                : (gpuAmdUsage >= 0f ? gpuAmdUsage : gpuIntelUsage);

            var sb = new StringBuilder(1024);
            sb.Append('{');
            sb.Append("\"backend\":").Append(JsonStr(backend));
            sb.Append(",\"elevated\":").Append(elevated ? "true" : "false");
            sb.Append(",\"cpu_freq_ghz\":").Append(JsonFloat(cpuFreqGhz));
            sb.Append(",\"cpu_usage\":").Append(JsonFloat(cpuUsage));
            sb.Append(",\"gpu_usage\":").Append(JsonFloat(gpuUsage));
            sb.Append(",\"cpu_temps\":"); AppendPairs(sb, cpuTemps);
            sb.Append(",\"gpu_temps\":"); AppendPairs(sb, gpuTemps);
            sb.Append(",\"hdd_temps\":"); AppendPairs(sb, hddTemps);
            sb.Append(",\"hdd_usage\":"); AppendPairs(sb, hddUsage);
            sb.Append(",\"mbd_temps\":"); AppendPairs(sb, mbdTemps);
            sb.Append('}');
            return sb.ToString();
        }

        private static void CollectCpu(IHardware hw, List<KeyValuePair<string, float>> temps, ref float freqGhz, ref float usage)
        {
            double clockSum = 0.0;
            int clockCount = 0;

            foreach (ISensor s in hw.Sensors)
            {
                if (!s.Value.HasValue) continue;
                float val = s.Value.Value;
                if (float.IsNaN(val) || float.IsInfinity(val)) continue;
                string name = s.Name ?? string.Empty;

                if (s.SensorType == SensorType.Temperature)
                {
                    if (val > 0f && val <= 150f && name.IndexOf("Distance to TjMax", StringComparison.OrdinalIgnoreCase) < 0)
                    {
                        AddUnique(temps, name, val);
                    }
                }
                else if (s.SensorType == SensorType.Clock)
                {
                    if (!string.Equals(name, "Bus Speed", StringComparison.OrdinalIgnoreCase) && val > 100f)
                    {
                        clockSum += val;
                        clockCount++;
                    }
                }
                else if (s.SensorType == SensorType.Load)
                {
                    if (string.Equals(name, "CPU Total", StringComparison.OrdinalIgnoreCase) && val >= 0f && val <= 100f)
                    {
                        usage = val;
                    }
                }
            }

            if (clockCount > 0 && freqGhz < 0f)
            {
                freqGhz = (float)(clockSum / clockCount / 1000.0);
            }
        }

        private static void CollectGpu(IHardware hw, List<KeyValuePair<string, float>> temps, ref float usage)
        {
            float coreTemp = -1f;
            var otherTemps = new List<KeyValuePair<string, float>>();
            float coreLoad = -1f;
            float maxLoad = -1f;
            string hwName = hw.Name ?? "GPU";

            foreach (ISensor s in hw.Sensors)
            {
                if (!s.Value.HasValue) continue;
                float val = s.Value.Value;
                if (float.IsNaN(val) || float.IsInfinity(val)) continue;
                string name = s.Name ?? string.Empty;

                if (s.SensorType == SensorType.Temperature && val > 0f && val <= 150f)
                {
                    if (string.Equals(name, "GPU Core", StringComparison.OrdinalIgnoreCase))
                    {
                        coreTemp = val;
                    }
                    else
                    {
                        otherTemps.Add(new KeyValuePair<string, float>(hwName + " · " + name, val));
                    }
                }
                else if (s.SensorType == SensorType.Load && val >= 0f && val <= 100f)
                {
                    if (string.Equals(name, "GPU Core", StringComparison.OrdinalIgnoreCase))
                    {
                        coreLoad = val;
                    }
                    if (val > maxLoad) maxLoad = val;
                }
            }

            if (coreTemp > 0f)
            {
                AddUnique(temps, hwName + " · GPU Core", coreTemp);
            }
            foreach (var kv in otherTemps)
            {
                AddUnique(temps, kv.Key, kv.Value);
            }
            if (usage < 0f)
            {
                usage = coreLoad >= 0f ? coreLoad : maxLoad;
            }
        }

        private static void CollectStorage(IHardware hw, List<KeyValuePair<string, float>> temps, List<KeyValuePair<string, float>> usage)
        {
            string hwName = string.IsNullOrWhiteSpace(hw.Name) ? "Storage" : hw.Name.Trim();
            float tempSum = 0f;
            int tempCount = 0;
            float primaryTemp = -1f;
            float totalActivity = -1f;

            foreach (ISensor s in hw.Sensors)
            {
                if (!s.Value.HasValue) continue;
                float val = s.Value.Value;
                if (float.IsNaN(val) || float.IsInfinity(val)) continue;
                string name = s.Name ?? string.Empty;

                if (s.SensorType == SensorType.Temperature && val > 0f && val <= 150f)
                {
                    if (string.Equals(name, "Temperature", StringComparison.OrdinalIgnoreCase) && primaryTemp < 0f)
                    {
                        primaryTemp = val;
                    }
                    tempSum += val;
                    tempCount++;
                }
                else if (s.SensorType == SensorType.Load && val >= 0f && val <= 100f)
                {
                    if (string.Equals(name, "Total Activity", StringComparison.OrdinalIgnoreCase))
                    {
                        totalActivity = val;
                    }
                }
            }

            if (primaryTemp > 0f)
            {
                AddUnique(temps, hwName, primaryTemp);
            }
            else if (tempCount > 0)
            {
                AddUnique(temps, hwName, tempSum / tempCount);
            }

            if (totalActivity >= 0f)
            {
                AddUnique(usage, hwName, totalActivity);
            }
        }

        private static void CollectMotherboard(IHardware hw, List<KeyValuePair<string, float>> temps)
        {
            CollectHardwareTempsRecursive(hw, temps);
        }

        private static void CollectHardwareTempsRecursive(IHardware hw, List<KeyValuePair<string, float>> temps)
        {
            string prefix = string.IsNullOrWhiteSpace(hw.Name) ? "Board" : hw.Name.Trim();
            foreach (ISensor s in hw.Sensors)
            {
                if (s.SensorType == SensorType.Temperature && s.Value.HasValue)
                {
                    float val = s.Value.Value;
                    if (!float.IsNaN(val) && !float.IsInfinity(val) && val > 0f && val <= 150f)
                    {
                        AddUnique(temps, prefix + " · " + (s.Name ?? "Temp"), val);
                    }
                }
            }
            if (hw.SubHardware != null)
            {
                foreach (IHardware sub in hw.SubHardware)
                {
                    CollectHardwareTempsRecursive(sub, temps);
                }
            }
        }

        private static void AddUnique(List<KeyValuePair<string, float>> list, string key, float val)
        {
            string k = key;
            int suffix = 1;
            while (list.Exists(x => string.Equals(x.Key, k, StringComparison.OrdinalIgnoreCase)))
            {
                k = key + " #" + suffix.ToString(CultureInfo.InvariantCulture);
                suffix++;
            }
            list.Add(new KeyValuePair<string, float>(k, val));
        }

        private static bool ParseBool(string json, string key, bool fallback)
        {
            string token = "\"" + key + "\"";
            int idx = json.IndexOf(token, StringComparison.OrdinalIgnoreCase);
            if (idx < 0) return fallback;
            int colon = json.IndexOf(':', idx + token.Length);
            if (colon < 0) return fallback;
            int i = colon + 1;
            while (i < json.Length && char.IsWhiteSpace(json[i])) i++;
            if (i + 4 <= json.Length && string.Compare(json, i, "true", 0, 4, StringComparison.OrdinalIgnoreCase) == 0) return true;
            if (i + 5 <= json.Length && string.Compare(json, i, "false", 0, 5, StringComparison.OrdinalIgnoreCase) == 0) return false;
            return fallback;
        }

        private static bool IsElevated()
        {
            try
            {
                using (WindowsIdentity id = WindowsIdentity.GetCurrent())
                {
                    WindowsPrincipal principal = new WindowsPrincipal(id);
                    return principal.IsInRole(WindowsBuiltInRole.Administrator);
                }
            }
            catch
            {
                return false;
            }
        }

        private static void AppendPairs(StringBuilder sb, List<KeyValuePair<string, float>> list)
        {
            sb.Append('[');
            for (int i = 0; i < list.Count; i++)
            {
                if (i > 0) sb.Append(',');
                sb.Append('[').Append(JsonStr(list[i].Key)).Append(',').Append(JsonFloat(list[i].Value)).Append(']');
            }
            sb.Append(']');
        }

        private static string JsonFloat(float v)
        {
            if (float.IsNaN(v) || float.IsInfinity(v)) return "-1";
            return Math.Round(v, 2).ToString(CultureInfo.InvariantCulture);
        }

        private static string JsonStr(string s)
        {
            if (s == null) return "\"\"";
            var sb = new StringBuilder(s.Length + 2);
            sb.Append('"');
            for (int i = 0; i < s.Length; i++)
            {
                char ch = s[i];
                switch (ch)
                {
                    case '"': sb.Append("\\\""); break;
                    case '\\': sb.Append("\\\\"); break;
                    case '\b': sb.Append("\\b"); break;
                    case '\f': sb.Append("\\f"); break;
                    case '\n': sb.Append("\\n"); break;
                    case '\r': sb.Append("\\r"); break;
                    case '\t': sb.Append("\\t"); break;
                    default:
                        if (ch < 0x20)
                        {
                            sb.Append("\\u");
                            sb.Append(((int)ch).ToString("x4", CultureInfo.InvariantCulture));
                        }
                        else
                        {
                            sb.Append(ch);
                        }
                        break;
                }
            }
            sb.Append('"');
            return sb.ToString();
        }
    }
}
