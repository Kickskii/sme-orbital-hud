using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Drawing;
using System.Drawing.Drawing2D;
using System.Drawing.Imaging;
using System.Drawing.Text;
using System.IO;
using System.Reflection;
using System.Runtime.InteropServices;
using System.Text;
using System.Text.RegularExpressions;
using System.Threading;
using System.Windows.Forms;
using System.Xml.Linq;
using Microsoft.Win32;
using TDx;

internal static class Program
{
    private enum HudPreset
    {
        Studio,
        Instrument,
        Avionics,
        Monolith
    }

    private sealed class PresetMeta
    {
        public HudPreset Preset;
        public string Id;
        public string DisplayName;
        public string Subtitle;
    }

    private static readonly PresetMeta[] Presets =
    {
        new PresetMeta { Preset = HudPreset.Studio, Id = "studio", DisplayName = "Studio Pro", Subtitle = "Matte DCC / Steel Blue" },
        new PresetMeta { Preset = HudPreset.Instrument, Id = "instrument", DisplayName = "Tactile Instrument", Subtitle = "Braun Carbon / Vermilion" },
        new PresetMeta { Preset = HudPreset.Avionics, Id = "avionics", DisplayName = "Avionics HUD", Subtitle = "Chamfered Telemetry / Amber" },
        new PresetMeta { Preset = HudPreset.Monolith, Id = "monolith", DisplayName = "Monolith OLED", Subtitle = "Pure Black / Negative Space" }
    };

    private static readonly string CoreDir = Find3DxWinCoreDir();
    private static readonly string CfgDir = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
        @"3Dconnexion\3DxWare\Cfg");
    private static readonly string LcdCfgPath = Path.Combine(CfgDir, "LCDCfg.xml");
    private static readonly string TiffPath = Path.Combine(CfgDir, "sp3.lcdcfg.tiff");
    private static readonly string ThemePath = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "theme.ini");
    private static readonly string LogPath = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "hud.log");

    private static readonly AutoResetEvent RenderTrigger = new AutoResetEvent(false);
    private static readonly object ThemeFileLock = new object();
    private static readonly HashSet<string> ResolveSeen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

    private static readonly string[] LeftKeys = { "V3DK_1", "V3DK_2", "V3DK_3", "V3DK_7", "V3DK_8", "V3DK_9" };
    private static readonly string[] RightKeys = { "V3DK_4", "V3DK_5", "V3DK_6", "V3DK_10", "V3DK_11", "V3DK_12" };
    private static readonly string[] AllKeys = {
        "V3DK_1", "V3DK_2", "V3DK_3", "V3DK_4", "V3DK_5", "V3DK_6",
        "V3DK_7", "V3DK_8", "V3DK_9", "V3DK_10", "V3DK_11", "V3DK_12"
    };

    private static readonly Dictionary<string, string> KeyNumbers = new Dictionary<string, string>(StringComparer.OrdinalIgnoreCase)
    {
        { "V3DK_1", "01" }, { "V3DK_2", "02" }, { "V3DK_3", "03" },
        { "V3DK_4", "04" }, { "V3DK_5", "05" }, { "V3DK_6", "06" },
        { "V3DK_7", "07" }, { "V3DK_8", "08" }, { "V3DK_9", "09" },
        { "V3DK_10", "10" }, { "V3DK_11", "11" }, { "V3DK_12", "12" }
    };

    private static volatile bool _exiting;
    private static volatile bool _invalidateCache;
    private static volatile bool _themeDirty = true;
    private static volatile bool _pendingWrite;
    private static volatile ProfileData _latestEventProfile;

    private static byte[] _lastWrittenTiff;
    private static string _lastRenderedStateKey;
    private static Theme _cachedTheme;
    private static DateTime _lastThemeWriteUtc;

    private static string _cachedBaseKey;
    private static Bitmap _cachedBaseBitmap;

    private static FocusAppProfile _focusProfile;
    private static MethodInfo _readActiveMethod;
    private static readonly Dictionary<string, CachedAppAssets> AssetCache = new Dictionary<string, CachedAppAssets>(StringComparer.OrdinalIgnoreCase);

    private static Control _uiMarshaller;
    private static NotifyIcon _trayIcon;
    private static ContextMenuStrip _trayMenu;
    private static readonly Dictionary<HudPreset, ToolStripMenuItem> PresetMenuItems = new Dictionary<HudPreset, ToolStripMenuItem>();
    private static Icon _currentTrayIcon;

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool DestroyIcon(IntPtr hIcon);

    private sealed class CachedButtonAsset
    {
        public string Label = "";
        public Bitmap NormalIcon;
        public Bitmap PressedIcon;
    }

    private sealed class CachedAppAssets
    {
        public string AppKey;
        public string DisplayTitle;
        public Bitmap AppIcon;
        public Dictionary<string, CachedButtonAsset> Buttons = new Dictionary<string, CachedButtonAsset>(StringComparer.OrdinalIgnoreCase);
    }

    [STAThread]
    private static void Main(string[] args)
    {
        HudPreset? cliPreset;
        bool cliNext;
        ParseCliArgs(args, out cliPreset, out cliNext);

        bool createdNew;
        using (var mutex = new Mutex(true, @"Local\SpaceMouseEnterpriseDarkMode", out createdNew))
        {
            if (cliNext)
            {
                HudPreset current = ReadPresetFromFile(ThemePath);
                HudPreset next = GetNextPreset(current);
                UpdatePresetInThemeFile(next, commentOutOverrides: true);
                if (!createdNew) return;
            }
            else if (cliPreset.HasValue)
            {
                UpdatePresetInThemeFile(cliPreset.Value, commentOutOverrides: true);
                if (!createdNew) return;
            }
            else if (!createdNew)
            {
                return;
            }

            try
            {
                Process.GetCurrentProcess().PriorityClass = ProcessPriorityClass.AboveNormal;
            }
            catch { }

            AppDomain.CurrentDomain.AssemblyResolve += Resolve3DxAssembly;
            RunWithTrayHost();
        }
    }

    private static void ParseCliArgs(string[] args, out HudPreset? cliPreset, out bool cliNext)
    {
        cliPreset = null;
        cliNext = false;
        if (args == null) return;

        for (int i = 0; i < args.Length; i++)
        {
            string arg = (args[i] ?? "").Trim();
            if (string.Equals(arg, "--next", StringComparison.OrdinalIgnoreCase) ||
                string.Equals(arg, "-next", StringComparison.OrdinalIgnoreCase))
            {
                cliNext = true;
            }
            else if ((string.Equals(arg, "--preset", StringComparison.OrdinalIgnoreCase) ||
                      string.Equals(arg, "-preset", StringComparison.OrdinalIgnoreCase)) &&
                     i + 1 < args.Length)
            {
                HudPreset parsed;
                if (TryParsePreset(args[i + 1], out parsed))
                {
                    cliPreset = parsed;
                }
                i++;
            }
            else if (arg.StartsWith("--preset=", StringComparison.OrdinalIgnoreCase))
            {
                HudPreset parsed;
                if (TryParsePreset(arg.Substring(9), out parsed))
                {
                    cliPreset = parsed;
                }
            }
        }
    }

    private static void RunWithTrayHost()
    {
        Application.EnableVisualStyles();
        Application.SetCompatibleTextRenderingDefault(false);

        _uiMarshaller = new Control();
        IntPtr unused = _uiMarshaller.Handle;

        InitTrayIcon();

        var worker = new Thread(RunRenderWorker)
        {
            Name = "HudRenderWorker",
            IsBackground = true,
            Priority = ThreadPriority.AboveNormal
        };
        worker.SetApartmentState(ApartmentState.STA);
        worker.Start();

        Application.Run();

        _exiting = true;
        RenderTrigger.Set();
        worker.Join(350);
        DisposeTrayIcon();
    }

    private static void InitTrayIcon()
    {
        try
        {
            _trayMenu = new ContextMenuStrip
            {
                Renderer = new DarkMenuRenderer(),
                ShowImageMargin = false,
                ShowCheckMargin = true,
                Font = new Font("Segoe UI", 9f, System.Drawing.FontStyle.Regular, GraphicsUnit.Point)
            };

            var headerItem = new ToolStripMenuItem("SME Orbital HUD") { Enabled = false };
            _trayMenu.Items.Add(headerItem);
            _trayMenu.Items.Add(new ToolStripSeparator());

            PresetMenuItems.Clear();
            foreach (var meta in Presets)
            {
                var captured = meta;
                var item = new ToolStripMenuItem(meta.DisplayName)
                {
                    ToolTipText = meta.Subtitle
                };
                item.Click += (s, e) => SwitchPresetFromUi(captured.Preset);
                PresetMenuItems[meta.Preset] = item;
                _trayMenu.Items.Add(item);
            }

            _trayMenu.Items.Add(new ToolStripSeparator());

            var cycleItem = new ToolStripMenuItem("Cycle Next Preset");
            cycleItem.Click += (s, e) => SwitchPresetFromUi(GetNextPreset(GetTheme().Preset));
            _trayMenu.Items.Add(cycleItem);

            var editItem = new ToolStripMenuItem("Open theme.ini");
            editItem.Click += (s, e) => OpenThemeIni();
            _trayMenu.Items.Add(editItem);

            var reloadItem = new ToolStripMenuItem("Reload Theme");
            reloadItem.Click += (s, e) =>
            {
                _themeDirty = true;
                _invalidateCache = true;
                RenderTrigger.Set();
            };
            _trayMenu.Items.Add(reloadItem);

            _trayMenu.Items.Add(new ToolStripSeparator());

            var exitItem = new ToolStripMenuItem("Exit");
            exitItem.Click += (s, e) => Application.ExitThread();
            _trayMenu.Items.Add(exitItem);

            _trayIcon = new NotifyIcon
            {
                ContextMenuStrip = _trayMenu,
                Visible = true
            };

            _trayIcon.MouseUp += (s, e) =>
            {
                if (e.Button == MouseButtons.Left)
                {
                    try
                    {
                        var mi = typeof(NotifyIcon).GetMethod("ShowContextMenu", BindingFlags.Instance | BindingFlags.NonPublic);
                        if (mi != null) mi.Invoke(_trayIcon, null);
                    }
                    catch { }
                }
            };

            SyncTrayWithTheme(GetTheme());
        }
        catch (Exception ex)
        {
            LogError("InitTrayIcon error: " + ex.Message);
        }
    }

    private static void DisposeTrayIcon()
    {
        try
        {
            if (_trayIcon != null)
            {
                _trayIcon.Visible = false;
                _trayIcon.Dispose();
                _trayIcon = null;
            }
            if (_currentTrayIcon != null)
            {
                _currentTrayIcon.Dispose();
                _currentTrayIcon = null;
            }
            if (_trayMenu != null)
            {
                _trayMenu.Dispose();
                _trayMenu = null;
            }
            if (_uiMarshaller != null)
            {
                _uiMarshaller.Dispose();
                _uiMarshaller = null;
            }
        }
        catch { }
    }

    private static void SwitchPresetFromUi(HudPreset preset)
    {
        UpdatePresetInThemeFile(preset, commentOutOverrides: true);
        _themeDirty = true;
        _invalidateCache = true;
        RenderTrigger.Set();
        SyncTrayWithTheme(GetTheme());
    }

    private static void OpenThemeIni()
    {
        try
        {
            if (!File.Exists(ThemePath))
            {
                UpdatePresetInThemeFile(HudPreset.Studio, commentOutOverrides: false);
            }
            Process.Start(new ProcessStartInfo("notepad.exe", "\"" + ThemePath + "\"") { UseShellExecute = true });
        }
        catch (Exception ex)
        {
            LogError("OpenThemeIni error: " + ex.Message);
        }
    }

    private static void SyncTrayWithTheme(Theme theme)
    {
        if (_trayIcon == null || theme == null) return;

        if (_uiMarshaller != null && _uiMarshaller.IsHandleCreated && _uiMarshaller.InvokeRequired)
        {
            try
            {
                _uiMarshaller.BeginInvoke((Action)(() => SyncTrayWithTheme(theme)));
            }
            catch { }
            return;
        }

        try
        {
            PresetMeta meta = GetPresetMeta(theme.Preset);
            string tip = "SME Orbital HUD — " + meta.DisplayName;
            _trayIcon.Text = tip.Length > 63 ? tip.Substring(0, 63) : tip;

            foreach (var kv in PresetMenuItems)
            {
                kv.Value.Checked = (kv.Key == theme.Preset);
            }

            Icon nextIcon = CreateTrayBadgeIcon(theme);
            Icon prevIcon = _currentTrayIcon;
            _currentTrayIcon = nextIcon;
            _trayIcon.Icon = nextIcon;
            if (prevIcon != null) prevIcon.Dispose();
        }
        catch { }
    }

    private static Icon CreateTrayBadgeIcon(Theme theme)
    {
        using (var bmp = new Bitmap(32, 32, PixelFormat.Format32bppArgb))
        using (var g = Graphics.FromImage(bmp))
        {
            PrepareGraphics(g);
            g.Clear(Color.Transparent);

            var body = new RectangleF(1f, 1f, 30f, 30f);
            using (var path = RoundedRect(body, 6f))
            using (var bg = new SolidBrush(Color.FromArgb(20, 20, 24)))
            using (var border = new Pen(Color.FromArgb(62, 62, 72), 1.5f))
            {
                g.FillPath(bg, path);
                g.DrawPath(border, path);
            }

            using (var acc = new SolidBrush(theme.TrayAccent))
            {
                g.FillRectangle(acc, 5f, 6f, 22f, 4f);
            }

            using (var pad = new SolidBrush(Color.FromArgb(195, 200, 212)))
            using (var activePad = new SolidBrush(theme.TrayAccent))
            {
                for (int r = 0; r < 2; r++)
                {
                    for (int c = 0; c < 3; c++)
                    {
                        float px = 5.5f + c * 7.5f;
                        float py = 14f + r * 6.5f;
                        var b = (r == 0 && c == 1) ? activePad : pad;
                        g.FillRectangle(b, px, py, 6f, 4.5f);
                    }
                }
            }

            IntPtr hIcon = bmp.GetHicon();
            try
            {
                using (var raw = Icon.FromHandle(hIcon))
                {
                    return (Icon)raw.Clone();
                }
            }
            finally
            {
                DestroyIcon(hIcon);
            }
        }
    }

    private sealed class DarkColorTable : ProfessionalColorTable
    {
        public override Color MenuBorder { get { return Color.FromArgb(50, 50, 58); } }
        public override Color MenuItemBorder { get { return Color.FromArgb(72, 108, 160); } }
        public override Color MenuItemSelected { get { return Color.FromArgb(42, 46, 56); } }
        public override Color MenuStripGradientBegin { get { return Color.FromArgb(24, 24, 28); } }
        public override Color MenuStripGradientEnd { get { return Color.FromArgb(24, 24, 28); } }
        public override Color ToolStripDropDownBackground { get { return Color.FromArgb(24, 24, 28); } }
        public override Color SeparatorDark { get { return Color.FromArgb(46, 46, 54); } }
        public override Color SeparatorLight { get { return Color.FromArgb(46, 46, 54); } }
        public override Color CheckBackground { get { return Color.FromArgb(42, 68, 104); } }
        public override Color CheckSelectedBackground { get { return Color.FromArgb(56, 92, 140); } }
    }

    private sealed class DarkMenuRenderer : ToolStripProfessionalRenderer
    {
        public DarkMenuRenderer() : base(new DarkColorTable()) { }

        protected override void OnRenderItemText(ToolStripItemTextRenderEventArgs e)
        {
            e.TextColor = e.Item.Enabled ? Color.FromArgb(232, 234, 240) : Color.FromArgb(128, 132, 144);
            base.OnRenderItemText(e);
        }

        protected override void OnRenderItemCheck(ToolStripItemImageRenderEventArgs e)
        {
            var r = e.ImageRectangle;
            Theme current = _cachedTheme;
            Color dotColor = current != null ? current.TrayAccent : Color.FromArgb(91, 142, 208);
            using (var b = new SolidBrush(dotColor))
            {
                e.Graphics.SmoothingMode = SmoothingMode.AntiAlias;
                e.Graphics.FillEllipse(b, r.X + 4, r.Y + 4, 7, 7);
            }
        }
    }

    private static string Find3DxWinCoreDir()
    {
        string[] regKeys = {
            @"SOFTWARE\3Dconnexion\3DxWare",
            @"SOFTWARE\WOW6432Node\3Dconnexion\3DxWare"
        };
        foreach (var subKey in regKeys)
        {
            try
            {
                using (var key = Registry.LocalMachine.OpenSubKey(subKey))
                {
                    if (key != null)
                    {
                        var val = key.GetValue("Home Directory") as string;
                        if (!string.IsNullOrWhiteSpace(val) && Directory.Exists(val))
                        {
                            return val.TrimEnd('\\');
                        }
                    }
                }
            }
            catch { }
        }

        string pf = Environment.GetFolderPath(Environment.SpecialFolder.ProgramFiles);
        string candidate = Path.Combine(pf, @"3Dconnexion\3DxWare\3DxWinCore");
        if (Directory.Exists(candidate)) return candidate;

        string pf86 = Environment.GetFolderPath(Environment.SpecialFolder.ProgramFilesX86);
        string candidate86 = Path.Combine(pf86, @"3Dconnexion\3DxWare\3DxWinCore");
        if (Directory.Exists(candidate86)) return candidate86;

        return candidate;
    }

    private static Assembly Resolve3DxAssembly(object sender, ResolveEventArgs args)
    {
        var name = args.Name.Split(',')[0];
        if (!ResolveSeen.Add(name))
        {
            return null;
        }
        string localDll = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, name + ".dll");
        if (File.Exists(localDll))
        {
            return Assembly.LoadFrom(localDll);
        }
        if (!string.IsNullOrEmpty(CoreDir))
        {
            string dllPath = Path.Combine(CoreDir, name + ".dll");
            if (File.Exists(dllPath))
            {
                return Assembly.LoadFrom(dllPath);
            }
            string exePath = Path.Combine(CoreDir, name + ".exe");
            if (File.Exists(exePath))
            {
                return Assembly.LoadFrom(exePath);
            }
        }
        return null;
    }

    private static void RunRenderWorker()
    {
        Directory.CreateDirectory(CfgDir);
        InitProfileClient();

        using (var cfgWatcher = CreateWatcher(CfgDir, "LCDCfg.xml", isTheme: false))
        using (var tiffWatcher = CreateWatcher(CfgDir, "sp3.lcdcfg.tiff", isTheme: false))
        using (var themeWatcher = CreateWatcher(AppDomain.CurrentDomain.BaseDirectory, "theme.ini", isTheme: true))
        {
            RenderAndWriteTiff(forceProfileRefresh: true);

            while (!_exiting)
            {
                int timeout = _pendingWrite ? 10 : 5000;
                bool signaled = RenderTrigger.WaitOne(timeout);
                if (_exiting) break;

                if (signaled)
                {
                    Thread.Sleep(1);
                    while (RenderTrigger.WaitOne(0)) { }
                }

                try
                {
                    if (HasThemeFileChanged())
                    {
                        _themeDirty = true;
                    }

                    bool ours = IsTiffOurs();
                    if (!ours || _pendingWrite || signaled || _invalidateCache || _themeDirty)
                    {
                        RenderAndWriteTiff(forceProfileRefresh: _invalidateCache);
                        _invalidateCache = false;
                    }
                }
                catch (Exception ex)
                {
                    LogError("Loop error: " + ex.Message);
                }
            }
        }
    }

    private static bool HasThemeFileChanged()
    {
        try
        {
            if (!File.Exists(ThemePath)) return false;
            DateTime utc = File.GetLastWriteTimeUtc(ThemePath);
            return utc != _lastThemeWriteUtc;
        }
        catch
        {
            return false;
        }
    }

    private static void InitProfileClient()
    {
        try
        {
            _focusProfile = new FocusAppProfile
            {
                DesiredIconSize = new System.Windows.Size(24, 24),
                DesiredImageSize = new System.Windows.Size(48, 32),
                ProductID = "c633"
            };
            _readActiveMethod = typeof(FocusAppProfile).GetMethod(
                "ReadActiveProfile",
                BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic);
            _focusProfile.ProfileChanged += (s, e) =>
            {
                if (e != null && e.Data != null)
                {
                    _latestEventProfile = e.Data;
                }
                RenderTrigger.Set();
            };
            _focusProfile.EnableRaisingEvents = true;
        }
        catch (Exception ex)
        {
            LogError("InitProfileClient error: " + ex.Message);
        }
    }

    private static FileSystemWatcher CreateWatcher(string directory, string filter, bool isTheme)
    {
        var watcher = new FileSystemWatcher(directory, filter)
        {
            NotifyFilter = NotifyFilters.LastWrite | NotifyFilters.FileName | NotifyFilters.CreationTime | NotifyFilters.Size,
            IncludeSubdirectories = false,
            EnableRaisingEvents = true
        };
        FileSystemEventHandler onEvt = (s, e) =>
        {
            if (isTheme) _themeDirty = true;
            RenderTrigger.Set();
        };
        watcher.Changed += onEvt;
        watcher.Created += onEvt;
        watcher.Renamed += (s, e) =>
        {
            if (isTheme) _themeDirty = true;
            RenderTrigger.Set();
        };
        return watcher;
    }

    private static bool IsTiffOurs()
    {
        if (_lastWrittenTiff == null || !File.Exists(TiffPath))
        {
            return false;
        }
        try
        {
            var fi = new FileInfo(TiffPath);
            if (fi.Length != _lastWrittenTiff.Length)
            {
                return false;
            }
            byte[] current = ReadBytesQuick(TiffPath);
            return BytesEqual(current, _lastWrittenTiff);
        }
        catch
        {
            return false;
        }
    }

    private sealed class HudState
    {
        public string AppName = "SpaceMouse Enterprise";
        public string AppExePath = "";
        public bool Rot = true;
        public bool Pan = false;
        public bool Dom = false;
        public string ButtonStyle = "IconsAndText";
        public string PressedKeyString = "";
        public string ButtonListString = "";
        public HashSet<string> PressedKeys = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

        public string BuildBaseKey(string extraProfileKey)
        {
            return string.Concat(AppName, "|", AppExePath, "|", Rot, "|", Pan, "|", Dom, "|", ButtonStyle, "|", ButtonListString, "|", extraProfileKey);
        }

        public string BuildStateKey(string extraProfileKey)
        {
            return string.Concat(BuildBaseKey(extraProfileKey), "|", PressedKeyString);
        }
    }

    private static HudState ReadLcdCfgState(out bool transientReadFailure)
    {
        transientReadFailure = false;
        if (!File.Exists(LcdCfgPath))
        {
            return new HudState();
        }

        string xml = ReadTextQuick(LcdCfgPath);
        if (string.IsNullOrWhiteSpace(xml))
        {
            transientReadFailure = true;
            return null;
        }

        try
        {
            var doc = XDocument.Parse(xml);
            var dev = doc.Root != null ? doc.Root.Element("Device") : null;
            if (dev == null)
            {
                return new HudState();
            }

            var state = new HudState();
            var layout = dev.Element("Layout");
            if (layout != null)
            {
                var bs = layout.Element("ButtonStyle");
                if (bs != null && !string.IsNullOrWhiteSpace(bs.Value))
                {
                    state.ButtonStyle = bs.Value.Trim();
                }
            }

            var filters = dev.Element("Filters");
            if (filters != null)
            {
                state.Rot = ParseBool(filters.Element("Rotation"), true);
                state.Pan = ParseBool(filters.Element("PanZoom"), false);
                state.Dom = ParseBool(filters.Element("Dominant"), false);
            }

            var info = dev.Element("InfoLine");
            if (info != null)
            {
                var txt = info.Element("Text");
                var app = info.Element("ApplicationName");
                if (txt != null && !string.IsNullOrWhiteSpace(txt.Value))
                {
                    state.AppName = txt.Value.Trim();
                }
                else if (app != null && !string.IsNullOrWhiteSpace(app.Value))
                {
                    state.AppName = app.Value.Trim();
                }

                var img = info.Element("Image");
                var src = img != null ? img.Element("Source") : null;
                if (src != null)
                {
                    state.AppExePath = src.Value.Trim();
                }
            }

            var buttonKeys = new List<string>();
            foreach (var btn in dev.Elements("Button"))
            {
                var v3dk = btn.Element("V3DK");
                if (v3dk == null) continue;
                string key = v3dk.Value.Trim();
                buttonKeys.Add(key);

                var pressed = btn.Element("Pressed");
                if (pressed != null && string.Equals(pressed.Value.Trim(), "true", StringComparison.OrdinalIgnoreCase))
                {
                    state.PressedKeys.Add(key);
                }
            }
            state.ButtonListString = string.Join(",", buttonKeys);

            if (state.PressedKeys.Count > 0)
            {
                var list = new List<string>(state.PressedKeys);
                list.Sort(StringComparer.OrdinalIgnoreCase);
                state.PressedKeyString = string.Join(",", list);
            }

            return state;
        }
        catch
        {
            transientReadFailure = true;
            return null;
        }
    }

    private static bool ParseBool(XElement el, bool fallback)
    {
        if (el == null) return fallback;
        bool val;
        return bool.TryParse(el.Value.Trim(), out val) ? val : fallback;
    }

    private static CachedAppAssets GetOrLoadAssets(HudState state, Theme theme, bool forceRefresh)
    {
        ProfileData evtProfile = _latestEventProfile;
        string cacheKey = !string.Equals(state.AppName, "SpaceMouse Enterprise", StringComparison.Ordinal)
            ? (state.AppName + "|" + state.AppExePath + "|" + state.ButtonListString)
            : (evtProfile != null ? (evtProfile.InfoLine + "|" + evtProfile.Name) : "");

        CachedAppAssets cached;
        if (!forceRefresh && !string.IsNullOrEmpty(cacheKey) && AssetCache.TryGetValue(cacheKey, out cached))
        {
            return cached;
        }

        ProfileData profile = null;
        if (evtProfile != null && (string.Equals(state.AppName, "SpaceMouse Enterprise", StringComparison.Ordinal) ||
            string.Equals(evtProfile.InfoLine, state.AppName, StringComparison.OrdinalIgnoreCase)))
        {
            profile = evtProfile;
        }
        if (profile == null && _focusProfile != null)
        {
            try
            {
                if (_readActiveMethod != null)
                {
                    _readActiveMethod.Invoke(_focusProfile, null);
                }
                profile = _focusProfile.Data;
            }
            catch (Exception ex)
            {
                LogError("ReadActiveProfile error: " + ex.Message);
            }
        }

        string title = state.AppName;
        if (profile != null && !string.IsNullOrWhiteSpace(profile.InfoLine))
        {
            title = profile.InfoLine;
        }
        title = FormatAppTitle(title);

        if (string.IsNullOrEmpty(cacheKey) && profile != null)
        {
            cacheKey = profile.InfoLine + "|" + profile.Name;
        }

        var assets = new CachedAppAssets
        {
            AppKey = cacheKey,
            DisplayTitle = title
        };

        try
        {
            Image appImg = profile != null ? profile.GetAppImage(new SizeF(20f, 20f)) : null;
            if (appImg == null && !string.IsNullOrEmpty(state.AppExePath) && File.Exists(state.AppExePath))
            {
                using (var ico = Icon.ExtractAssociatedIcon(state.AppExePath))
                {
                    if (ico != null) appImg = ico.ToBitmap();
                }
            }
            if (appImg != null)
            {
                assets.AppIcon = appImg as Bitmap ?? new Bitmap(appImg);
                if (!ReferenceEquals(assets.AppIcon, appImg)) appImg.Dispose();
            }
        }
        catch { }

        foreach (var k in AllKeys)
        {
            var btnAsset = new CachedButtonAsset();
            if (profile != null)
            {
                try { btnAsset.Label = profile.GetText(k) ?? ""; } catch { }
                try
                {
                    using (Image raw = profile.GetImage(k, new SizeF(28f, 28f)))
                    {
                        if (raw != null)
                        {
                            btnAsset.NormalIcon = RecolorIcon(raw, theme.IconLight, brightBg: false, brightHighlight: Color.Empty);
                            btnAsset.PressedIcon = RecolorIcon(
                                raw,
                                theme.PressedIconLight,
                                brightBg: theme.PressedIsBright,
                                brightHighlight: theme.PressedIconHighlight);
                        }
                    }
                }
                catch { }
            }
            assets.Buttons[k] = btnAsset;
        }

        if (profile != null && !string.IsNullOrWhiteSpace(profile.InfoLine) && !string.IsNullOrEmpty(cacheKey))
        {
            if (AssetCache.Count > 32)
            {
                AssetCache.Clear();
            }
            AssetCache[cacheKey] = assets;
        }
        return assets;
    }

    private sealed class Theme
    {
        public HudPreset Preset = HudPreset.Studio;
        public Color Canvas;
        public Color Header;
        public Color HeaderBorder;
        public Color HeaderText;
        public Color Accent;
        public Color TrayAccent;
        public Color CardTop;
        public Color CardBottom;
        public Color CardBorder;
        public Color CardTopHighlight;
        public Color CardEmpty;
        public Color CardEmptyBorder;
        public Color CardPressedTop;
        public Color CardPressedBottom;
        public Color CardPressedBorder;
        public Color Text;
        public Color PressedText;
        public Color IconLight;
        public Color PressedIconLight;
        public bool PressedIsBright;
        public Color PressedIconHighlight;
        public float CardRadius = 2f;
        public bool UseChamfer;
        public bool BorderlessCards;
        public bool ShowKeyNumbers;
        public bool ShowCenterTick;

        public static Theme FromPreset(HudPreset preset)
        {
            switch (preset)
            {
                case HudPreset.Instrument:
                    return new Theme
                    {
                        Preset = HudPreset.Instrument,
                        Canvas = ColorTranslator.FromHtml("#0A0A0C"),
                        Header = ColorTranslator.FromHtml("#0A0A0C"),
                        HeaderBorder = ColorTranslator.FromHtml("#1E1E24"),
                        HeaderText = ColorTranslator.FromHtml("#F0EFEA"),
                        Accent = ColorTranslator.FromHtml("#FF4D2E"),
                        TrayAccent = ColorTranslator.FromHtml("#FF4D2E"),
                        CardTop = ColorTranslator.FromHtml("#16161A"),
                        CardBottom = ColorTranslator.FromHtml("#16161A"),
                        CardBorder = ColorTranslator.FromHtml("#25252C"),
                        CardTopHighlight = ColorTranslator.FromHtml("#16161A"),
                        CardEmpty = ColorTranslator.FromHtml("#0E0E11"),
                        CardEmptyBorder = ColorTranslator.FromHtml("#1A1A1F"),
                        CardPressedTop = ColorTranslator.FromHtml("#FF4D2E"),
                        CardPressedBottom = ColorTranslator.FromHtml("#FF4D2E"),
                        CardPressedBorder = ColorTranslator.FromHtml("#FF735A"),
                        Text = ColorTranslator.FromHtml("#E2E0D8"),
                        PressedText = ColorTranslator.FromHtml("#0A0A0C"),
                        IconLight = ColorTranslator.FromHtml("#EAE8E0"),
                        PressedIconLight = ColorTranslator.FromHtml("#0A0A0C"),
                        PressedIsBright = true,
                        PressedIconHighlight = ColorTranslator.FromHtml("#FFE0D8"),
                        CardRadius = 2f,
                        ShowKeyNumbers = true,
                        ShowCenterTick = true
                    };

                case HudPreset.Avionics:
                    return new Theme
                    {
                        Preset = HudPreset.Avionics,
                        Canvas = ColorTranslator.FromHtml("#05070A"),
                        Header = ColorTranslator.FromHtml("#080C12"),
                        HeaderBorder = ColorTranslator.FromHtml("#172230"),
                        HeaderText = ColorTranslator.FromHtml("#E6EDF5"),
                        Accent = ColorTranslator.FromHtml("#F5A623"),
                        TrayAccent = ColorTranslator.FromHtml("#F5A623"),
                        CardTop = ColorTranslator.FromHtml("#0C1118"),
                        CardBottom = ColorTranslator.FromHtml("#0C1118"),
                        CardBorder = ColorTranslator.FromHtml("#1A2736"),
                        CardTopHighlight = ColorTranslator.FromHtml("#0C1118"),
                        CardEmpty = ColorTranslator.FromHtml("#070A0F"),
                        CardEmptyBorder = ColorTranslator.FromHtml("#111924"),
                        CardPressedTop = ColorTranslator.FromHtml("#D98E14"),
                        CardPressedBottom = ColorTranslator.FromHtml("#C27A0A"),
                        CardPressedBorder = ColorTranslator.FromHtml("#FFC14D"),
                        Text = ColorTranslator.FromHtml("#C8D4E2"),
                        PressedText = ColorTranslator.FromHtml("#080A0D"),
                        IconLight = ColorTranslator.FromHtml("#D8E2EE"),
                        PressedIconLight = ColorTranslator.FromHtml("#080A0D"),
                        PressedIsBright = true,
                        PressedIconHighlight = ColorTranslator.FromHtml("#FFF0CE"),
                        CardRadius = 5f,
                        UseChamfer = true
                    };

                case HudPreset.Monolith:
                    return new Theme
                    {
                        Preset = HudPreset.Monolith,
                        Canvas = ColorTranslator.FromHtml("#000000"),
                        Header = ColorTranslator.FromHtml("#000000"),
                        HeaderBorder = ColorTranslator.FromHtml("#1C1E24"),
                        HeaderText = ColorTranslator.FromHtml("#F5F5F7"),
                        Accent = ColorTranslator.FromHtml("#F5F5F7"),
                        TrayAccent = ColorTranslator.FromHtml("#F5F5F7"),
                        CardTop = ColorTranslator.FromHtml("#111216"),
                        CardBottom = ColorTranslator.FromHtml("#111216"),
                        CardBorder = ColorTranslator.FromHtml("#111216"),
                        CardTopHighlight = ColorTranslator.FromHtml("#111216"),
                        CardEmpty = ColorTranslator.FromHtml("#07080A"),
                        CardEmptyBorder = ColorTranslator.FromHtml("#07080A"),
                        CardPressedTop = ColorTranslator.FromHtml("#F5F5F7"),
                        CardPressedBottom = ColorTranslator.FromHtml("#F5F5F7"),
                        CardPressedBorder = ColorTranslator.FromHtml("#F5F5F7"),
                        Text = ColorTranslator.FromHtml("#D2D4DC"),
                        PressedText = ColorTranslator.FromHtml("#000000"),
                        IconLight = ColorTranslator.FromHtml("#ECEEF2"),
                        PressedIconLight = ColorTranslator.FromHtml("#000000"),
                        PressedIsBright = true,
                        PressedIconHighlight = ColorTranslator.FromHtml("#FFFFFF"),
                        CardRadius = 2f,
                        BorderlessCards = true
                    };

                case HudPreset.Studio:
                default:
                    return new Theme
                    {
                        Preset = HudPreset.Studio,
                        Canvas = ColorTranslator.FromHtml("#161619"),
                        Header = ColorTranslator.FromHtml("#1D1D21"),
                        HeaderBorder = ColorTranslator.FromHtml("#2B2B32"),
                        HeaderText = ColorTranslator.FromHtml("#ECECEF"),
                        Accent = ColorTranslator.FromHtml("#3E6CA8"),
                        TrayAccent = ColorTranslator.FromHtml("#5B8ED0"),
                        CardTop = ColorTranslator.FromHtml("#222227"),
                        CardBottom = ColorTranslator.FromHtml("#222227"),
                        CardBorder = ColorTranslator.FromHtml("#323239"),
                        CardTopHighlight = ColorTranslator.FromHtml("#222227"),
                        CardEmpty = ColorTranslator.FromHtml("#1A1A1E"),
                        CardEmptyBorder = ColorTranslator.FromHtml("#25252B"),
                        CardPressedTop = ColorTranslator.FromHtml("#3E6CA8"),
                        CardPressedBottom = ColorTranslator.FromHtml("#3E6CA8"),
                        CardPressedBorder = ColorTranslator.FromHtml("#699BE0"),
                        Text = ColorTranslator.FromHtml("#D8D8DF"),
                        PressedText = ColorTranslator.FromHtml("#FFFFFF"),
                        IconLight = ColorTranslator.FromHtml("#DCDCE3"),
                        PressedIconLight = ColorTranslator.FromHtml("#FFFFFF"),
                        PressedIsBright = false,
                        CardRadius = 2f
                    };
            }
        }
    }

    private static PresetMeta GetPresetMeta(HudPreset preset)
    {
        foreach (var m in Presets)
        {
            if (m.Preset == preset) return m;
        }
        return Presets[0];
    }

    private static HudPreset GetNextPreset(HudPreset current)
    {
        for (int i = 0; i < Presets.Length; i++)
        {
            if (Presets[i].Preset == current)
            {
                return Presets[(i + 1) % Presets.Length].Preset;
            }
        }
        return HudPreset.Studio;
    }

    private static bool TryParsePreset(string raw, out HudPreset preset)
    {
        string s = (raw ?? "").Trim().ToLowerInvariant().Replace(" ", "").Replace("-", "").Replace("_", "");
        switch (s)
        {
            case "studio":
            case "studiopro":
                preset = HudPreset.Studio;
                return true;
            case "instrument":
            case "tactile":
            case "tactileinstrument":
                preset = HudPreset.Instrument;
                return true;
            case "avionics":
            case "avionicshud":
            case "hud":
                preset = HudPreset.Avionics;
                return true;
            case "monolith":
            case "monolitholed":
            case "oled":
                preset = HudPreset.Monolith;
                return true;
            default:
                preset = HudPreset.Studio;
                return false;
        }
    }

    private static HudPreset ReadPresetFromFile(string path)
    {
        lock (ThemeFileLock)
        {
            if (!File.Exists(path)) return HudPreset.Studio;
            try
            {
                foreach (var raw in File.ReadAllLines(path))
                {
                    string line = raw.Trim();
                    if (line.Length == 0 || line.StartsWith("#") || line.StartsWith(";")) continue;
                    int eq = line.IndexOf('=');
                    if (eq <= 0) continue;
                    string key = line.Substring(0, eq).Trim();
                    if (string.Equals(key, "preset", StringComparison.OrdinalIgnoreCase))
                    {
                        HudPreset parsed;
                        if (TryParsePreset(line.Substring(eq + 1), out parsed))
                        {
                            return parsed;
                        }
                    }
                }
            }
            catch { }
            return HudPreset.Studio;
        }
    }

    private static void UpdatePresetInThemeFile(HudPreset preset, bool commentOutOverrides)
    {
        string id = GetPresetMeta(preset).Id;
        lock (ThemeFileLock)
        {
            try
            {
                var outLines = new List<string>();
                bool wrotePreset = false;

                if (File.Exists(ThemePath))
                {
                    foreach (var raw in File.ReadAllLines(ThemePath))
                    {
                        string trimmed = raw.Trim();
                        int eq = trimmed.IndexOf('=');
                        if (!trimmed.StartsWith("#") && !trimmed.StartsWith(";") && eq > 0)
                        {
                            string key = trimmed.Substring(0, eq).Trim();
                            if (string.Equals(key, "preset", StringComparison.OrdinalIgnoreCase))
                            {
                                outLines.Add("Preset=" + id);
                                wrotePreset = true;
                                continue;
                            }
                            if (commentOutOverrides && IsColorOverrideKey(key))
                            {
                                outLines.Add("#" + trimmed);
                                continue;
                            }
                        }
                        outLines.Add(raw);
                    }
                }

                if (!wrotePreset)
                {
                    var header = new List<string>
                    {
                        "# SME Orbital HUD Configuration",
                        "# Available presets: studio | instrument | avionics | monolith",
                        "Preset=" + id
                    };
                    if (outLines.Count > 0)
                    {
                        header.Add("");
                        header.AddRange(outLines);
                    }
                    outLines = header;
                }

                File.WriteAllLines(ThemePath, outLines.ToArray(), Encoding.UTF8);
            }
            catch (Exception ex)
            {
                LogError("UpdatePresetInThemeFile error: " + ex.Message);
            }
        }
    }

    private static bool IsColorOverrideKey(string key)
    {
        switch (key.ToLowerInvariant())
        {
            case "canvascolor":
            case "headercolor":
            case "headerbordercolor":
            case "headertextcolor":
            case "accentcolor":
            case "cardtopcolor":
            case "cardbottomcolor":
            case "cardbordercolor":
            case "cardtophighlightcolor":
            case "cardemptycolor":
            case "cardemptybordercolor":
            case "cardpressedtopcolor":
            case "cardpressedbottomcolor":
            case "cardpressedbordercolor":
            case "textcolor":
            case "iconlightcolor":
                return true;
            default:
                return false;
        }
    }

    private static Theme GetTheme()
    {
        if (!_themeDirty && _cachedTheme != null)
        {
            return _cachedTheme;
        }

        lock (ThemeFileLock)
        {
            if (!_themeDirty && _cachedTheme != null)
            {
                return _cachedTheme;
            }

            _themeDirty = false;
            string[] lines = null;
            if (File.Exists(ThemePath))
            {
                try
                {
                    _lastThemeWriteUtc = File.GetLastWriteTimeUtc(ThemePath);
                    lines = File.ReadAllLines(ThemePath);
                }
                catch { }
            }

            HudPreset preset = HudPreset.Studio;
            if (lines != null)
            {
                foreach (var raw in lines)
                {
                    string line = raw.Trim();
                    if (line.Length == 0 || line.StartsWith("#") || line.StartsWith(";")) continue;
                    int eq = line.IndexOf('=');
                    if (eq <= 0) continue;
                    string key = line.Substring(0, eq).Trim();
                    if (string.Equals(key, "preset", StringComparison.OrdinalIgnoreCase))
                    {
                        HudPreset parsed;
                        if (TryParsePreset(line.Substring(eq + 1), out parsed))
                        {
                            preset = parsed;
                        }
                        break;
                    }
                }
            }

            var theme = Theme.FromPreset(preset);
            if (lines != null)
            {
                foreach (var raw in lines)
                {
                    string line = raw.Trim();
                    if (line.Length == 0 || line.StartsWith("#") || line.StartsWith(";")) continue;
                    int eq = line.IndexOf('=');
                    if (eq <= 0) continue;
                    string key = line.Substring(0, eq).Trim();
                    string val = line.Substring(eq + 1).Trim();
                    if (!Regex.IsMatch(val, "^#([0-9a-fA-F]{6}|[0-9a-fA-F]{8})$")) continue;
                    string hex6 = val.Length == 9 ? "#" + val.Substring(3) : val;
                    Color c = ColorTranslator.FromHtml(hex6);
                    switch (key.ToLowerInvariant())
                    {
                        case "canvascolor": theme.Canvas = c; break;
                        case "headercolor": theme.Header = c; break;
                        case "headerbordercolor": theme.HeaderBorder = c; break;
                        case "headertextcolor": theme.HeaderText = c; break;
                        case "accentcolor":
                            theme.Accent = c;
                            theme.TrayAccent = c;
                            break;
                        case "cardtopcolor": theme.CardTop = c; break;
                        case "cardbottomcolor": theme.CardBottom = c; break;
                        case "cardbordercolor": theme.CardBorder = c; break;
                        case "cardtophighlightcolor": theme.CardTopHighlight = c; break;
                        case "cardemptycolor": theme.CardEmpty = c; break;
                        case "cardemptybordercolor": theme.CardEmptyBorder = c; break;
                        case "cardpressedtopcolor": theme.CardPressedTop = c; break;
                        case "cardpressedbottomcolor": theme.CardPressedBottom = c; break;
                        case "cardpressedbordercolor": theme.CardPressedBorder = c; break;
                        case "textcolor": theme.Text = c; break;
                        case "iconlightcolor": theme.IconLight = c; break;
                    }
                }
            }

            _cachedTheme = theme;
            return theme;
        }
    }

    private static void RenderAndWriteTiff(bool forceProfileRefresh)
    {
        bool themeWasDirty = _themeDirty;
        var theme = GetTheme();
        if (themeWasDirty)
        {
            AssetCache.Clear();
            InvalidateBaseBitmap();
            SyncTrayWithTheme(theme);
        }

        bool transientReadFailure;
        var state = ReadLcdCfgState(out transientReadFailure);
        if (transientReadFailure || state == null)
        {
            _pendingWrite = true;
            return;
        }

        var evtProf = _latestEventProfile;
        string extraProfileKey = evtProf != null ? (evtProf.InfoLine + "|" + evtProf.Name) : "";
        string baseKey = state.BuildBaseKey(extraProfileKey) + "|" + theme.Preset;
        string stateKey = state.BuildStateKey(extraProfileKey) + "|" + theme.Preset;

        if (!forceProfileRefresh && !themeWasDirty && _lastWrittenTiff != null && string.Equals(stateKey, _lastRenderedStateKey, StringComparison.Ordinal))
        {
            if (!IsTiffOurs())
            {
                _pendingWrite = !WriteBytesQuick(TiffPath, _lastWrittenTiff);
            }
            else
            {
                _pendingWrite = false;
            }
            return;
        }

        var assets = GetOrLoadAssets(state, theme, forceProfileRefresh);

        if (_cachedBaseBitmap == null || !string.Equals(_cachedBaseKey, baseKey, StringComparison.Ordinal) || forceProfileRefresh || themeWasDirty)
        {
            InvalidateBaseBitmap();
            var baseBmp = new Bitmap(640, 150, PixelFormat.Format24bppRgb);
            baseBmp.SetResolution(96f, 96f);
            using (var g = Graphics.FromImage(baseBmp))
            {
                PrepareGraphics(g);
                g.Clear(theme.Canvas);
                DrawHeader(g, state, assets, theme);
                DrawChromeGuides(g, theme);
                DrawKeyDeck(g, state, assets, theme, drawOnlyPressed: false);
            }
            _cachedBaseBitmap = baseBmp;
            _cachedBaseKey = baseKey;
        }

        byte[] tiffBytes;
        if (state.PressedKeys.Count == 0)
        {
            tiffBytes = EncodeUncompressedTiff(_cachedBaseBitmap);
        }
        else
        {
            using (var frame = (Bitmap)_cachedBaseBitmap.Clone())
            {
                using (var g = Graphics.FromImage(frame))
                {
                    PrepareGraphics(g);
                    DrawKeyDeck(g, state, assets, theme, drawOnlyPressed: true);
                }
                tiffBytes = EncodeUncompressedTiff(frame);
            }
        }

        if (_lastWrittenTiff != null && BytesEqual(tiffBytes, _lastWrittenTiff) && IsTiffOurs())
        {
            _lastRenderedStateKey = stateKey;
            _pendingWrite = false;
            return;
        }

        if (WriteBytesQuick(TiffPath, tiffBytes))
        {
            _lastWrittenTiff = tiffBytes;
            _lastRenderedStateKey = stateKey;
            _pendingWrite = false;
        }
        else
        {
            _pendingWrite = true;
        }
    }

    private static void InvalidateBaseBitmap()
    {
        if (_cachedBaseBitmap != null)
        {
            _cachedBaseBitmap.Dispose();
            _cachedBaseBitmap = null;
        }
        _cachedBaseKey = null;
    }

    private static void PrepareGraphics(Graphics g)
    {
        g.SmoothingMode = SmoothingMode.AntiAlias;
        g.InterpolationMode = InterpolationMode.HighQualityBicubic;
        g.PixelOffsetMode = PixelOffsetMode.HighQuality;
        g.TextRenderingHint = TextRenderingHint.AntiAliasGridFit;
    }

    private static void DrawChromeGuides(Graphics g, Theme theme)
    {
        if (theme.ShowCenterTick)
        {
            using (var p = new Pen(Color.FromArgb(34, 34, 42), 1f))
            {
                g.DrawLine(p, 320f, 34f, 320f, 144f);
            }
        }

        if (theme.Preset == HudPreset.Avionics)
        {
            using (var p = new Pen(Color.FromArgb(37, 55, 75), 1f))
            {
                DrawBankBrackets(g, p, 3.5f, 30.5f, 316.5f, 147f);
                DrawBankBrackets(g, p, 323.5f, 30.5f, 636.5f, 147f);
            }
        }
    }

    private static void DrawBankBrackets(Graphics g, Pen p, float l, float t, float r, float b)
    {
        const float arm = 6f;
        g.DrawLines(p, new[] { new PointF(l + arm, t), new PointF(l, t), new PointF(l, t + arm) });
        g.DrawLines(p, new[] { new PointF(r - arm, t), new PointF(r, t), new PointF(r, t + arm) });
        g.DrawLines(p, new[] { new PointF(l + arm, b), new PointF(l, b), new PointF(l, b - arm) });
        g.DrawLines(p, new[] { new PointF(r - arm, b), new PointF(r, b), new PointF(r, b - arm) });
    }

    private static void DrawHeader(Graphics g, HudState state, CachedAppAssets assets, Theme theme)
    {
        using (var hdrBrush = new SolidBrush(theme.Header))
        {
            g.FillRectangle(hdrBrush, 0, 0, 640, 27);
        }
        using (var divPen = new Pen(theme.HeaderBorder, 1f))
        {
            g.DrawLine(divPen, 0, 27, 640, 27);
        }

        int textLeft = 10;
        if (theme.Preset == HudPreset.Instrument)
        {
            using (var mark = new SolidBrush(theme.Accent))
            {
                g.FillRectangle(mark, 7, 7, 3, 13);
            }
            textLeft = 16;
            if (assets.AppIcon != null)
            {
                g.DrawImage(assets.AppIcon, new Rectangle(15, 4, 18, 18));
                textLeft = 38;
            }
        }
        else if (theme.Preset == HudPreset.Avionics)
        {
            using (var p = new Pen(theme.Accent, 1.5f))
            {
                g.DrawLines(p, new[] { new PointF(11f, 6f), new PointF(7f, 6f), new PointF(7f, 21f), new PointF(11f, 21f) });
            }
            textLeft = 15;
            if (assets.AppIcon != null)
            {
                g.DrawImage(assets.AppIcon, new Rectangle(14, 4, 18, 18));
                textLeft = 37;
            }
        }
        else if (theme.Preset == HudPreset.Studio)
        {
            using (var mark = new SolidBrush(theme.Accent))
            {
                g.FillRectangle(mark, 0, 0, 2, 27);
            }
            if (assets.AppIcon != null)
            {
                g.DrawImage(assets.AppIcon, new Rectangle(9, 4, 18, 18));
                textLeft = 33;
            }
        }
        else
        {
            if (assets.AppIcon != null)
            {
                g.DrawImage(assets.AppIcon, new Rectangle(9, 4, 18, 18));
                textLeft = 33;
            }
        }

        int rightLimit = DrawHeaderIndicators(g, state, theme);

        string titleText = assets.DisplayTitle;
        Font titleFont;
        if (theme.Preset == HudPreset.Instrument)
        {
            titleText = titleText.ToUpperInvariant();
            titleFont = new Font("Consolas", 9.0f, System.Drawing.FontStyle.Bold, GraphicsUnit.Point);
        }
        else if (theme.Preset == HudPreset.Avionics)
        {
            titleText = titleText.ToUpperInvariant();
            titleFont = new Font("Bahnschrift", 9.5f, System.Drawing.FontStyle.Bold, GraphicsUnit.Point);
        }
        else
        {
            titleFont = new Font("Segoe UI Semibold", 9.25f, System.Drawing.FontStyle.Bold, GraphicsUnit.Point);
        }

        using (titleFont)
        using (var brush = new SolidBrush(theme.HeaderText))
        using (var sf = new StringFormat { Trimming = StringTrimming.EllipsisCharacter, FormatFlags = StringFormatFlags.NoWrap, LineAlignment = StringAlignment.Center })
        {
            if (theme.Preset == HudPreset.Avionics)
            {
                SizeF measured = g.MeasureString(titleText, titleFont, 420, sf);
                var titleRect = new RectangleF(textLeft, 1, Math.Min(measured.Width + 4f, Math.Max(60, rightLimit - textLeft)), 25);
                g.DrawString(titleText, titleFont, brush, titleRect, sf);

                float badgeX = titleRect.Right + 8f;
                if (badgeX + 56f < rightLimit)
                {
                    using (var tagFont = new Font("Consolas", 7.0f, System.Drawing.FontStyle.Regular, GraphicsUnit.Point))
                    using (var tagBrush = new SolidBrush(Color.FromArgb(90, 113, 138)))
                    {
                        g.DrawString("PID:C633", tagFont, tagBrush, new RectangleF(badgeX, 2f, rightLimit - badgeX, 23f), sf);
                    }
                }
            }
            else
            {
                var titleRect = new RectangleF(textLeft, 1, Math.Max(80, rightLimit - textLeft), 25);
                g.DrawString(titleText, titleFont, brush, titleRect, sf);
            }
        }
    }

    private static int DrawHeaderIndicators(Graphics g, HudState state, Theme theme)
    {
        if (theme.Preset == HudPreset.Instrument)
        {
            int rx = 632;
            rx = DrawLedFlag(g, rx, "DOM", state.Dom, ColorTranslator.FromHtml("#F59E0B"), ColorTranslator.FromHtml("#F0EFEA"));
            rx = DrawLedFlag(g, rx - 8, "PAN", state.Pan, ColorTranslator.FromHtml("#F0EFEA"), ColorTranslator.FromHtml("#F0EFEA"));
            rx = DrawLedFlag(g, rx - 8, "ROT", state.Rot, theme.Accent, ColorTranslator.FromHtml("#F0EFEA"));
            return rx - 10;
        }

        if (theme.Preset == HudPreset.Monolith)
        {
            int rx = 632;
            rx = DrawLetterFlag(g, rx, "D", state.Dom);
            rx = DrawLetterFlag(g, rx - 10, "P", state.Pan);
            rx = DrawLetterFlag(g, rx - 10, "R", state.Rot);
            return rx - 12;
        }

        if (theme.Preset == HudPreset.Avionics)
        {
            int rx = 633;
            int gap = 4;
            rx = DrawTagBox(g, rx - 35, 5, 35, 17, "DOM", state.Dom,
                Color.FromArgb(46, 28, 12), theme.Accent, Color.FromArgb(255, 224, 166), chamfer: true);
            rx = DrawTagBox(g, rx - 34 - gap, 5, 34, 17, "PAN", state.Pan,
                Color.FromArgb(14, 42, 34), Color.FromArgb(52, 211, 153), Color.FromArgb(167, 243, 208), chamfer: true);
            rx = DrawTagBox(g, rx - 34 - gap, 5, 34, 17, "ROT", state.Rot,
                Color.FromArgb(42, 30, 10), theme.Accent, Color.FromArgb(255, 219, 153), chamfer: true);
            return rx - 10;
        }

        // Studio Pro compact square tags
        int sx = 633;
        int sgap = 4;
        sx = DrawTagBox(g, sx - 34, 5, 34, 17, "DOM", state.Dom,
            Color.FromArgb(62, 47, 26), Color.FromArgb(168, 123, 50), Color.FromArgb(245, 212, 150), chamfer: false);
        sx = DrawTagBox(g, sx - 33 - sgap, 5, 33, 17, "PAN", state.Pan,
            Color.FromArgb(30, 58, 50), Color.FromArgb(61, 133, 110), Color.FromArgb(182, 236, 218), chamfer: false);
        sx = DrawTagBox(g, sx - 33 - sgap, 5, 33, 17, "ROT", state.Rot,
            Color.FromArgb(38, 56, 80), Color.FromArgb(84, 134, 198), Color.FromArgb(220, 234, 250), chamfer: false);
        return sx - 10;
    }

    private static int DrawLedFlag(Graphics g, int rightEdge, string label, bool active, Color dotActive, Color textActive)
    {
        const int width = 34;
        int left = rightEdge - width;
        Color dot = active ? dotActive : Color.FromArgb(40, 40, 48);
        Color fg = active ? textActive : Color.FromArgb(74, 74, 86);

        using (var db = new SolidBrush(dot))
        {
            g.FillEllipse(db, left, 11f, 5f, 5f);
        }
        using (var font = new Font("Consolas", 7.25f, System.Drawing.FontStyle.Bold, GraphicsUnit.Point))
        using (var tb = new SolidBrush(fg))
        using (var sf = new StringFormat { Alignment = StringAlignment.Near, LineAlignment = StringAlignment.Center })
        {
            g.DrawString(label, font, tb, new RectangleF(left + 7f, 1f, width - 6f, 25f), sf);
        }
        return left;
    }

    private static int DrawLetterFlag(Graphics g, int rightEdge, string letter, bool active)
    {
        const int width = 12;
        int left = rightEdge - width;
        Color fg = active ? Color.FromArgb(245, 245, 247) : Color.FromArgb(46, 49, 59);
        using (var font = new Font("Segoe UI", 8.0f, System.Drawing.FontStyle.Bold, GraphicsUnit.Point))
        using (var tb = new SolidBrush(fg))
        using (var sf = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center })
        {
            g.DrawString(letter, font, tb, new RectangleF(left, 1f, width, 25f), sf);
        }
        return left;
    }

    private static int DrawTagBox(Graphics g, int x, int y, int w, int h, string text, bool active, Color activeFill, Color activeBorder, Color activeText, bool chamfer)
    {
        var rect = new RectangleF(x, y, w, h);
        Color fill = active ? activeFill : Color.FromArgb(26, 26, 31);
        Color border = active ? activeBorder : Color.FromArgb(44, 44, 52);
        Color fg = active ? activeText : Color.FromArgb(92, 92, 104);

        using (var path = chamfer ? ChamferRect(rect, 3f) : RoundedRect(rect, 1.5f))
        using (var b = new SolidBrush(fill))
        using (var p = new Pen(border, 1f))
        {
            g.FillPath(b, path);
            g.DrawPath(p, path);
        }

        string fontName = chamfer ? "Bahnschrift" : "Segoe UI";
        using (var font = new Font(fontName, 7.0f, System.Drawing.FontStyle.Bold, GraphicsUnit.Point))
        using (var tb = new SolidBrush(fg))
        using (var sf = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center })
        {
            g.DrawString(text, font, tb, new RectangleF(x, y + 0.5f, w, h), sf);
        }
        return x;
    }

    private static string FormatAppTitle(string raw)
    {
        if (string.IsNullOrWhiteSpace(raw)) return "SpaceMouse Enterprise";
        string s = raw.Trim();
        if (s.EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
        {
            s = s.Substring(0, s.Length - 4);
        }
        if (s.Length > 1 && char.IsLower(s[0]))
        {
            s = char.ToUpperInvariant(s[0]) + s.Substring(1);
        }
        return s;
    }

    private static void DrawKeyDeck(Graphics g, HudState state, CachedAppAssets assets, Theme theme, bool drawOnlyPressed)
    {
        for (int i = 0; i < 6; i++)
        {
            int row = i / 3;
            int col = i % 3;
            int y = 33 + row * (54 + 4);

            int xLeft = 6 + col * (100 + 4);
            if (!drawOnlyPressed || state.PressedKeys.Contains(LeftKeys[i]))
            {
                DrawKeyCard(g, new RectangleF(xLeft, y, 100, 54), LeftKeys[i], state, assets, theme, drawOnlyPressed);
            }

            int xRight = 326 + col * (100 + 4);
            if (!drawOnlyPressed || state.PressedKeys.Contains(RightKeys[i]))
            {
                DrawKeyCard(g, new RectangleF(xRight, y, 100, 54), RightKeys[i], state, assets, theme, drawOnlyPressed);
            }
        }
    }

    private static void DrawKeyCard(Graphics g, RectangleF rect, string vKey, HudState state, CachedAppAssets assets, Theme theme, bool isPressed)
    {
        CachedButtonAsset btnAsset;
        assets.Buttons.TryGetValue(vKey, out btnAsset);
        string label = btnAsset != null ? btnAsset.Label : "";
        Bitmap icon = btnAsset != null ? (isPressed ? btnAsset.PressedIcon : btnAsset.NormalIcon) : null;
        bool isEmpty = string.IsNullOrWhiteSpace(label) && icon == null;

        if (isPressed)
        {
            using (var clr = new SolidBrush(theme.Canvas))
            {
                g.FillRectangle(clr, rect.X - 1f, rect.Y - 1f, rect.Width + 2f, rect.Height + 2f);
            }
        }

        using (var path = theme.UseChamfer ? ChamferRect(rect, theme.CardRadius) : RoundedRect(rect, theme.CardRadius))
        {
            if (isEmpty)
            {
                using (var b = new SolidBrush(theme.CardEmpty))
                {
                    g.FillPath(b, path);
                }
                if (!theme.BorderlessCards)
                {
                    using (var p = new Pen(theme.CardEmptyBorder, 1f))
                    {
                        g.DrawPath(p, path);
                    }
                }
                DrawKeyIndexTag(g, rect, vKey, theme, isEmpty: true, isPressed: false);
                return;
            }

            Color topC = isPressed ? theme.CardPressedTop : theme.CardTop;
            Color botC = isPressed ? theme.CardPressedBottom : theme.CardBottom;
            Color brdC = isPressed ? theme.CardPressedBorder : theme.CardBorder;

            if (topC == botC)
            {
                using (var solid = new SolidBrush(topC))
                {
                    g.FillPath(solid, path);
                }
            }
            else
            {
                using (var grad = new LinearGradientBrush(rect, topC, botC, LinearGradientMode.Vertical))
                {
                    g.FillPath(grad, path);
                }
            }

            if (!theme.BorderlessCards || isPressed)
            {
                using (var pen = new Pen(brdC, isPressed ? 1.4f : 1f))
                {
                    g.DrawPath(pen, path);
                }
            }
        }

        DrawKeyIndexTag(g, rect, vKey, theme, isEmpty: false, isPressed: isPressed);

        bool showText = !string.Equals(state.ButtonStyle, "IconsOnly", StringComparison.OrdinalIgnoreCase)
                        && !string.IsNullOrWhiteSpace(label);
        bool showIcon = !string.Equals(state.ButtonStyle, "TextOnly", StringComparison.OrdinalIgnoreCase)
                        && icon != null;

        if (showIcon)
        {
            float iconSize = showText ? 22f : 28f;
            float scale = Math.Min(iconSize / icon.Width, iconSize / icon.Height);
            float dw = icon.Width * scale;
            float dh = icon.Height * scale;
            float ix = rect.X + (rect.Width - dw) / 2f;
            float iy = showText ? (rect.Y + 6f + (22f - dh) / 2f) : (rect.Y + (rect.Height - dh) / 2f);
            g.DrawImage(icon, ix, iy, dw, dh);
        }

        if (showText)
        {
            Color fg = isPressed ? theme.PressedText : theme.Text;
            float fontSize = label.Length > 15 ? 7.1f : 7.65f;
            string fontFamily = theme.Preset == HudPreset.Avionics ? "Bahnschrift"
                              : theme.Preset == HudPreset.Instrument ? "Segoe UI"
                              : "Segoe UI";
            System.Drawing.FontStyle fontStyle = (isPressed && theme.PressedIsBright)
                ? System.Drawing.FontStyle.Bold
                : System.Drawing.FontStyle.Regular;

            RectangleF textRect = showIcon
                ? new RectangleF(rect.X + 3f, rect.Y + 31f, rect.Width - 6f, 19f)
                : new RectangleF(rect.X + 5f, rect.Y + 4f, rect.Width - 10f, rect.Height - 8f);

            using (var font = new Font(fontFamily, fontSize, fontStyle, GraphicsUnit.Point))
            using (var tb = new SolidBrush(fg))
            using (var sf = new StringFormat
            {
                Alignment = StringAlignment.Center,
                LineAlignment = StringAlignment.Center,
                Trimming = StringTrimming.EllipsisCharacter,
                FormatFlags = showIcon ? StringFormatFlags.NoWrap : 0
            })
            {
                g.DrawString(label, font, tb, textRect, sf);
            }
        }
    }

    private static void DrawKeyIndexTag(Graphics g, RectangleF rect, string vKey, Theme theme, bool isEmpty, bool isPressed)
    {
        if (!theme.ShowKeyNumbers) return;
        string num;
        if (!KeyNumbers.TryGetValue(vKey, out num)) return;

        Color tagColor = isPressed
            ? Color.FromArgb(95, 22, 10)
            : (isEmpty ? Color.FromArgb(46, 46, 54) : Color.FromArgb(78, 78, 90));

        using (var font = new Font("Consolas", 6.25f, System.Drawing.FontStyle.Regular, GraphicsUnit.Point))
        using (var tb = new SolidBrush(tagColor))
        {
            g.DrawString(num, font, tb, rect.X + 3.5f, rect.Y + 2.5f);
        }
    }

    private static Bitmap RecolorIcon(Image source, Color strokeTarget, bool brightBg, Color brightHighlight)
    {
        var bmp = new Bitmap(source.Width, source.Height, PixelFormat.Format32bppArgb);
        using (var g = Graphics.FromImage(bmp))
        {
            g.DrawImage(source, 0, 0, source.Width, source.Height);
        }

        var data = bmp.LockBits(new Rectangle(0, 0, bmp.Width, bmp.Height), ImageLockMode.ReadWrite, PixelFormat.Format32bppArgb);
        int byteCount = Math.Abs(data.Stride) * bmp.Height;
        byte[] px = new byte[byteCount];
        Marshal.Copy(data.Scan0, px, 0, byteCount);

        for (int i = 0; i < px.Length; i += 4)
        {
            byte b = px[i];
            byte g = px[i + 1];
            byte r = px[i + 2];
            byte a = px[i + 3];
            if (a == 0) continue;

            int max = Math.Max(r, Math.Max(g, b));
            int min = Math.Min(r, Math.Min(g, b));
            int diff = max - min;
            double lum = 0.299 * r + 0.587 * g + 0.114 * b;

            if (diff <= 30)
            {
                if (!brightBg)
                {
                    if (lum < 155.0)
                    {
                        double t = 1.0 - (lum / 155.0) * 0.28;
                        px[i] = ClampByte(strokeTarget.B * t);
                        px[i + 1] = ClampByte(strokeTarget.G * t);
                        px[i + 2] = ClampByte(strokeTarget.R * t);
                    }
                    else
                    {
                        double shade = 44.0 + ((lum - 155.0) / 100.0) * 48.0;
                        px[i] = ClampByte(shade + 16);
                        px[i + 1] = ClampByte(shade + 6);
                        px[i + 2] = ClampByte(shade);
                    }
                }
                else
                {
                    if (lum < 155.0)
                    {
                        double t = (lum / 155.0) * 0.24;
                        px[i] = ClampByte(strokeTarget.B + (255 - strokeTarget.B) * t);
                        px[i + 1] = ClampByte(strokeTarget.G + (255 - strokeTarget.G) * t);
                        px[i + 2] = ClampByte(strokeTarget.R + (255 - strokeTarget.R) * t);
                    }
                    else
                    {
                        double t = 0.72 + ((lum - 155.0) / 100.0) * 0.28;
                        px[i] = ClampByte(brightHighlight.B * t);
                        px[i + 1] = ClampByte(brightHighlight.G * t);
                        px[i + 2] = ClampByte(brightHighlight.R * t);
                    }
                }
            }
            else if (!brightBg && lum < 75.0)
            {
                double boost = 75.0 / Math.Max(lum, 1.0);
                px[i] = ClampByte(b * boost);
                px[i + 1] = ClampByte(g * boost);
                px[i + 2] = ClampByte(r * boost);
            }
        }

        Marshal.Copy(px, 0, data.Scan0, byteCount);
        bmp.UnlockBits(data);
        return bmp;
    }

    private static byte ClampByte(double v)
    {
        if (v < 0) return 0;
        if (v > 255) return 255;
        return (byte)v;
    }

    private static GraphicsPath RoundedRect(RectangleF bounds, float radius)
    {
        float d = radius * 2f;
        var path = new GraphicsPath();
        path.AddArc(bounds.X, bounds.Y, d, d, 180, 90);
        path.AddArc(bounds.Right - d, bounds.Y, d, d, 270, 90);
        path.AddArc(bounds.Right - d, bounds.Bottom - d, d, d, 0, 90);
        path.AddArc(bounds.X, bounds.Bottom - d, d, d, 90, 90);
        path.CloseFigure();
        return path;
    }

    private static GraphicsPath ChamferRect(RectangleF r, float c)
    {
        var path = new GraphicsPath();
        path.AddPolygon(new[]
        {
            new PointF(r.X + c, r.Y),
            new PointF(r.Right - c, r.Y),
            new PointF(r.Right, r.Y + c),
            new PointF(r.Right, r.Bottom - c),
            new PointF(r.Right - c, r.Bottom),
            new PointF(r.X + c, r.Bottom),
            new PointF(r.X, r.Bottom - c),
            new PointF(r.X, r.Y + c)
        });
        return path;
    }

    private static byte[] EncodeUncompressedTiff(Bitmap bmp)
    {
        ImageCodecInfo tiffCodec = null;
        foreach (var c in ImageCodecInfo.GetImageEncoders())
        {
            if (c.MimeType == "image/tiff")
            {
                tiffCodec = c;
                break;
            }
        }
        using (var ms = new MemoryStream())
        using (var ep = new EncoderParameters(1))
        {
            ep.Param[0] = new EncoderParameter(System.Drawing.Imaging.Encoder.Compression, (long)EncoderValue.CompressionNone);
            bmp.Save(ms, tiffCodec, ep);
            return ms.ToArray();
        }
    }

    private static string ReadTextQuick(string path)
    {
        for (int i = 0; i < 3; i++)
        {
            try
            {
                using (var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                using (var sr = new StreamReader(fs))
                {
                    return sr.ReadToEnd();
                }
            }
            catch (IOException)
            {
                if (i < 2) Thread.Sleep(4);
            }
        }
        return null;
    }

    private static byte[] ReadBytesQuick(string path)
    {
        for (int i = 0; i < 2; i++)
        {
            try
            {
                using (var fs = new FileStream(path, FileMode.Open, FileAccess.Read, FileShare.ReadWrite))
                using (var ms = new MemoryStream())
                {
                    fs.CopyTo(ms);
                    return ms.ToArray();
                }
            }
            catch (IOException)
            {
                if (i == 0) Thread.Sleep(4);
            }
        }
        return null;
    }

    private static bool WriteBytesQuick(string path, byte[] data)
    {
        for (int i = 0; i < 2; i++)
        {
            try
            {
                using (var fs = new FileStream(path, FileMode.Create, FileAccess.Write, FileShare.Read))
                {
                    fs.Write(data, 0, data.Length);
                }
                return true;
            }
            catch (IOException)
            {
                if (i == 0) Thread.Sleep(5);
            }
        }
        return false;
    }

    private static bool BytesEqual(byte[] a, byte[] b)
    {
        if (a == null || b == null || a.Length != b.Length) return false;
        for (int i = 0; i < a.Length; i++)
        {
            if (a[i] != b[i]) return false;
        }
        return true;
    }

    private static void LogError(string msg)
    {
        try
        {
            File.AppendAllText(LogPath, DateTime.Now.ToString("HH:mm:ss ") + msg + Environment.NewLine);
        }
        catch { }
    }
}
