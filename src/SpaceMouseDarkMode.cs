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
using System.Text.RegularExpressions;
using System.Threading;
using System.Xml.Linq;
using Microsoft.Win32;
using TDx;

internal static class Program
{
    private static readonly string CoreDir = Find3DxWinCoreDir();
    private static readonly string CfgDir = Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),
        @"3Dconnexion\3DxWare\Cfg");
    private static readonly string LcdCfgPath = Path.Combine(CfgDir, "LCDCfg.xml");
    private static readonly string TiffPath = Path.Combine(CfgDir, "sp3.lcdcfg.tiff");
    private static readonly string ThemePath = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "theme.ini");
    private static readonly string LogPath = Path.Combine(AppDomain.CurrentDomain.BaseDirectory, "hud.log");

    private static readonly AutoResetEvent RenderTrigger = new AutoResetEvent(false);
    private static readonly HashSet<string> ResolveSeen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);

    private static readonly string[] LeftKeys = { "V3DK_1", "V3DK_2", "V3DK_3", "V3DK_7", "V3DK_8", "V3DK_9" };
    private static readonly string[] RightKeys = { "V3DK_4", "V3DK_5", "V3DK_6", "V3DK_10", "V3DK_11", "V3DK_12" };
    private static readonly string[] AllKeys = {
        "V3DK_1", "V3DK_2", "V3DK_3", "V3DK_7", "V3DK_8", "V3DK_9",
        "V3DK_4", "V3DK_5", "V3DK_6", "V3DK_10", "V3DK_11", "V3DK_12"
    };

    private static volatile bool _invalidateCache;
    private static volatile bool _themeDirty = true;
    private static volatile bool _pendingWrite;
    private static volatile ProfileData _latestEventProfile;

    private static byte[] _lastWrittenTiff;
    private static string _lastRenderedStateKey;
    private static Theme _cachedTheme;

    private static string _cachedBaseKey;
    private static Bitmap _cachedBaseBitmap;

    private static FocusAppProfile _focusProfile;
    private static MethodInfo _readActiveMethod;
    private static readonly Dictionary<string, CachedAppAssets> AssetCache = new Dictionary<string, CachedAppAssets>(StringComparer.OrdinalIgnoreCase);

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
    private static void Main()
    {
        bool createdNew;
        using (var mutex = new Mutex(true, @"Local\SpaceMouseEnterpriseDarkMode", out createdNew))
        {
            if (!createdNew)
            {
                return;
            }

            try
            {
                Process.GetCurrentProcess().PriorityClass = ProcessPriorityClass.AboveNormal;
                Thread.CurrentThread.Priority = ThreadPriority.AboveNormal;
            }
            catch { }

            AppDomain.CurrentDomain.AssemblyResolve += Resolve3DxAssembly;
            RunMainLoop();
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

    private static void RunMainLoop()
    {
        Directory.CreateDirectory(CfgDir);
        InitProfileClient();

        using (var cfgWatcher = CreateWatcher(CfgDir, "LCDCfg.xml", isTheme: false))
        using (var tiffWatcher = CreateWatcher(CfgDir, "sp3.lcdcfg.tiff", isTheme: false))
        using (var themeWatcher = CreateWatcher(AppDomain.CurrentDomain.BaseDirectory, "theme.ini", isTheme: true))
        {
            RenderAndWriteTiff(forceProfileRefresh: true);

            while (true)
            {
                int timeout = _pendingWrite ? 10 : 15000;
                bool signaled = RenderTrigger.WaitOne(timeout);
                if (signaled)
                {
                    // Minimal 1ms coalesce for rapid button press/release edges.
                    Thread.Sleep(1);
                    while (RenderTrigger.WaitOne(0)) { }
                }

                try
                {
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
                // Note: Intentionally do NOT use <InfoLine><ButtonPressed> here; 3DxService's
                // InfoLineButtonPressedThread keeps that element populated for ~1-2s after release.
            }

            var buttonKeys = new List<string>();
            foreach (var btn in dev.Elements("Button"))
            {
                var v3dk = btn.Element("V3DK");
                if (v3dk == null) continue;
                string key = v3dk.Value.Trim();
                buttonKeys.Add(key);

                // Real-time key state matching TDx.Lcd.DeviceData.IsKeyPress (<Button><Pressed>true</Pressed>).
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
                            btnAsset.NormalIcon = RecolorIconForDarkMode(raw, theme.IconLight);
                            btnAsset.PressedIcon = RecolorIconForDarkMode(raw, Color.White);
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
        public Color Canvas = ColorTranslator.FromHtml("#0b0e14");
        public Color Header = ColorTranslator.FromHtml("#10151f");
        public Color HeaderBorder = ColorTranslator.FromHtml("#1f293a");
        public Color HeaderText = ColorTranslator.FromHtml("#f1f5f9");
        public Color Accent = ColorTranslator.FromHtml("#38bdf8");
        public Color CardTop = ColorTranslator.FromHtml("#1b2331");
        public Color CardBottom = ColorTranslator.FromHtml("#141a24");
        public Color CardBorder = ColorTranslator.FromHtml("#293548");
        public Color CardTopHighlight = ColorTranslator.FromHtml("#34435c");
        public Color CardEmpty = ColorTranslator.FromHtml("#0f131b");
        public Color CardEmptyBorder = ColorTranslator.FromHtml("#18202e");
        public Color CardPressedTop = ColorTranslator.FromHtml("#155e8f");
        public Color CardPressedBottom = ColorTranslator.FromHtml("#0d3e61");
        public Color CardPressedBorder = ColorTranslator.FromHtml("#38bdf8");
        public Color Text = ColorTranslator.FromHtml("#dbe4f0");
        public Color IconLight = ColorTranslator.FromHtml("#e6edf6");
    }

    private static Theme GetTheme()
    {
        if (!_themeDirty && _cachedTheme != null)
        {
            return _cachedTheme;
        }

        _themeDirty = false;
        var theme = new Theme();
        if (File.Exists(ThemePath))
        {
            try
            {
                foreach (var raw in File.ReadAllLines(ThemePath))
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
                        case "accentcolor": theme.Accent = c; break;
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
            catch { }
        }

        _cachedTheme = theme;
        return theme;
    }

    private static void RenderAndWriteTiff(bool forceProfileRefresh)
    {
        bool themeWasDirty = _themeDirty;
        var theme = GetTheme();
        if (themeWasDirty)
        {
            AssetCache.Clear();
            InvalidateBaseBitmap();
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
        string baseKey = state.BuildBaseKey(extraProfileKey);
        string stateKey = state.BuildStateKey(extraProfileKey);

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
        using (var accBrush = new SolidBrush(theme.Accent))
        {
            g.FillRectangle(accBrush, 0, 0, 3, 27);
        }

        int textLeft = 10;
        if (assets.AppIcon != null)
        {
            g.DrawImage(assets.AppIcon, new Rectangle(9, 4, 19, 19));
            textLeft = 34;
        }

        int pillY = 5;
        int pillH = 17;
        int rightX = 633;
        int domW = 36;
        int panW = 34;
        int rotW = 34;
        int gap = 4;

        DrawStatusPill(g, rightX - domW, pillY, domW, pillH, "DOM", state.Dom,
            Color.FromArgb(46, 33, 15), Color.FromArgb(245, 158, 11), Color.FromArgb(253, 230, 138));
        rightX -= domW + gap;
        DrawStatusPill(g, rightX - panW, pillY, panW, pillH, "PAN", state.Pan,
            Color.FromArgb(14, 46, 36), Color.FromArgb(52, 211, 153), Color.FromArgb(167, 243, 208));
        rightX -= panW + gap;
        DrawStatusPill(g, rightX - rotW, pillY, rotW, pillH, "ROT", state.Rot,
            Color.FromArgb(13, 43, 62), theme.Accent, Color.FromArgb(186, 230, 253));
        rightX -= 10;

        using (var font = new Font("Segoe UI Semibold", 9.5f, System.Drawing.FontStyle.Bold, GraphicsUnit.Point))
        using (var brush = new SolidBrush(theme.HeaderText))
        using (var sf = new StringFormat { Trimming = StringTrimming.EllipsisCharacter, FormatFlags = StringFormatFlags.NoWrap, LineAlignment = StringAlignment.Center })
        {
            var titleRect = new RectangleF(textLeft, 1, Math.Max(80, rightX - textLeft), 25);
            g.DrawString(assets.DisplayTitle, font, brush, titleRect, sf);
        }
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

    private static void DrawStatusPill(Graphics g, int x, int y, int w, int h, string text, bool active, Color activeFill, Color activeBorder, Color activeText)
    {
        var rect = new RectangleF(x, y, w, h);
        Color fill = active ? activeFill : Color.FromArgb(19, 24, 34);
        Color border = active ? activeBorder : Color.FromArgb(34, 43, 60);
        Color fg = active ? activeText : Color.FromArgb(88, 102, 126);

        using (var path = RoundedRect(rect, 4f))
        using (var b = new SolidBrush(fill))
        using (var p = new Pen(border, 1f))
        {
            g.FillPath(b, path);
            g.DrawPath(p, path);
        }

        using (var font = new Font("Segoe UI", 7.0f, System.Drawing.FontStyle.Bold, GraphicsUnit.Point))
        using (var tb = new SolidBrush(fg))
        using (var sf = new StringFormat { Alignment = StringAlignment.Center, LineAlignment = StringAlignment.Center })
        {
            g.DrawString(text, font, tb, new RectangleF(x, y + 0.5f, w, h), sf);
        }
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

        using (var path = RoundedRect(rect, 6f))
        {
            if (isEmpty)
            {
                using (var b = new SolidBrush(theme.CardEmpty))
                using (var p = new Pen(theme.CardEmptyBorder, 1f))
                {
                    g.FillPath(b, path);
                    g.DrawPath(p, path);
                }
                return;
            }

            Color topC = isPressed ? theme.CardPressedTop : theme.CardTop;
            Color botC = isPressed ? theme.CardPressedBottom : theme.CardBottom;
            Color brdC = isPressed ? theme.CardPressedBorder : theme.CardBorder;

            using (var grad = new LinearGradientBrush(rect, topC, botC, LinearGradientMode.Vertical))
            using (var pen = new Pen(brdC, isPressed ? 1.4f : 1f))
            {
                g.FillPath(grad, path);
                g.DrawPath(pen, path);
            }

            if (!isPressed)
            {
                using (var hiPen = new Pen(theme.CardTopHighlight, 1f))
                {
                    g.DrawLine(hiPen, rect.X + 6, rect.Y + 1, rect.Right - 6, rect.Y + 1);
                }
            }
        }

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
            Color fg = isPressed ? Color.White : theme.Text;
            float fontSize = label.Length > 15 ? 7.25f : 7.75f;
            RectangleF textRect = showIcon
                ? new RectangleF(rect.X + 3f, rect.Y + 31f, rect.Width - 6f, 19f)
                : new RectangleF(rect.X + 5f, rect.Y + 4f, rect.Width - 10f, rect.Height - 8f);

            using (var font = new Font("Segoe UI", fontSize, System.Drawing.FontStyle.Regular, GraphicsUnit.Point))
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

    private static Bitmap RecolorIconForDarkMode(Image source, Color lightTarget)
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
                if (lum < 155.0)
                {
                    double t = 1.0 - (lum / 155.0) * 0.28;
                    px[i] = ClampByte(lightTarget.B * t);
                    px[i + 1] = ClampByte(lightTarget.G * t);
                    px[i + 2] = ClampByte(lightTarget.R * t);
                }
                else
                {
                    double shade = 44.0 + ((lum - 155.0) / 100.0) * 48.0;
                    px[i] = ClampByte(shade + 16);
                    px[i + 1] = ClampByte(shade + 6);
                    px[i + 2] = ClampByte(shade);
                }
            }
            else if (lum < 75.0)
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
            ep.Param[0] = new EncoderParameter(Encoder.Compression, (long)EncoderValue.CompressionNone);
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
