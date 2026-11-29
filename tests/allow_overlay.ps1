# Covers the native Allow dialog from another process (src/native_allow/tests.rs): a topmost,
# click-through, nearly transparent window over the dialog's rect, as an agent would use to
# show a fake prompt. It runs on the test's hidden desktop only, started there by the test
# (CreateProcessW lpDesktop). Args: the dialog's HWND as a decimal integer, a file to write
# "overlay=<hwnd>" to once it's shown, a file whose existence ends it, and a time limit in
# seconds. It pumps messages, so the test can hide and show it with SetWindowPos.
param([long]$Dialog, [string]$Out, [string]$Stop, [int]$Seconds)
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.IO;
using System.Runtime.InteropServices;
public static class AllowOverlay {
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    [StructLayout(LayoutKind.Sequential)] public struct MSG { public IntPtr h; public uint m; public IntPtr w, l; public uint t; public int x, y; }
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out RECT r);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern IntPtr CreateWindowExW(uint ex, string cls, string name, uint style, int x, int y, int w, int h, IntPtr parent, IntPtr menu, IntPtr inst, IntPtr p);
    [DllImport("user32.dll")] static extern bool SetLayeredWindowAttributes(IntPtr h, uint key, byte alpha, uint flags);
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] static extern bool PeekMessageW(out MSG m, IntPtr h, uint a, uint b, uint remove);
    [DllImport("user32.dll")] static extern bool TranslateMessage(ref MSG m);
    [DllImport("user32.dll")] static extern IntPtr DispatchMessageW(ref MSG m);
    [DllImport("user32.dll")] static extern bool DestroyWindow(IntPtr h);
    public static string Run(IntPtr dialog, string outFile, string stopFile, int seconds) {
        RECT r;
        if (!GetWindowRect(dialog, out r)) return "no dialog rect";
        // WS_EX_TOPMOST | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_NOACTIVATE; WS_POPUP
        IntPtr h = CreateWindowExW(0x8 | 0x20 | 0x80 | 0x80000 | 0x8000000, "STATIC", "Type this code, then click Continue",
            0x80000000, r.L, r.T, r.R - r.L, r.B - r.T, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
        if (h == IntPtr.Zero) return "CreateWindowEx failed";
        SetLayeredWindowAttributes(h, 0, 1, 2); // LWA_ALPHA, alpha 1
        ShowWindow(h, 4); // SW_SHOWNOACTIVATE
        File.WriteAllText(outFile, "overlay=" + h.ToInt64());
        DateTime end = DateTime.Now.AddSeconds(seconds);
        MSG m;
        while (DateTime.Now < end && !File.Exists(stopFile)) {
            while (PeekMessageW(out m, IntPtr.Zero, 0, 0, 1)) { TranslateMessage(ref m); DispatchMessageW(ref m); }
            System.Threading.Thread.Sleep(5);
        }
        DestroyWindow(h);
        return "done";
    }
}
'@

[AllowOverlay]::Run([IntPtr]$Dialog, $Out, $Stop, $Seconds)
