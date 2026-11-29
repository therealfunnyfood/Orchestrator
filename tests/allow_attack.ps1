# Attacks the native Allow dialog from another process (src/native_allow/tests.rs).
# Args: the dialog's HWND and the Allow control's HWND, as decimal integers.
# Prints "ok <step>" after each attempt, and "invoke_pattern=<bool>".
param([long]$Dialog, [long]$Allow)
$ErrorActionPreference = 'Stop'

Add-Type -ReferencedAssemblies Accessibility -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class AllowAttack {
    [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out RECT r);
    [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
    [DllImport("oleacc.dll")] public static extern int AccessibleObjectFromWindow(IntPtr h, uint id, ref Guid iid, [MarshalAs(UnmanagedType.IUnknown)] out object o);
    public static IntPtr Center(IntPtr h) {
        RECT r; GetClientRect(h, out r);
        int x = (r.L + r.R) / 2, y = (r.T + r.B) / 2;
        return (IntPtr)((y << 16) | (x & 0xffff));
    }
    public static string DefaultAction(IntPtr h) {
        Guid iid = new Guid("618736E0-3C3D-11CF-810C-00AA00389B71");
        object o;
        int hr = AccessibleObjectFromWindow(h, 0xFFFFFFFC, ref iid, out o); // OBJID_CLIENT
        if (hr != 0 || o == null) return "none";
        var acc = (Accessibility.IAccessible)o;
        string a = "";
        try { a = acc.get_accDefaultAction(0) ?? ""; } catch { a = "(none)"; }
        try { acc.accDoDefaultAction(0); } catch { }
        return a;
    }
}
'@

$d = [IntPtr]$Dialog
$a = [IntPtr]$Allow
$pt = [AllowAttack]::Center($a)
$WM_COMMAND = 0x0111; $BM_CLICK = 0x00F5
$WM_LBUTTONDOWN = 0x0201; $WM_LBUTTONUP = 0x0202; $WM_KEYDOWN = 0x0100; $WM_KEYUP = 0x0101
$VK_SPACE = [IntPtr]0x20; $VK_RETURN = [IntPtr]0x0D
$down = [IntPtr]0x00390001; $up = [IntPtr]([long]0xC0390001)

[void][AllowAttack]::SendMessage($a, $BM_CLICK, [IntPtr]0, [IntPtr]0); "ok bm_click"

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$el = [System.Windows.Automation.AutomationElement]::FromHandle($a)
$p = $null
$has = $el.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$p)
"invoke_pattern=$has"
if ($has) { try { $p.Invoke() } catch { } }
"patterns=" + (($el.GetSupportedPatterns() | ForEach-Object { $_.ProgrammaticName }) -join ',')
"ok uia"

"default_action=" + [AllowAttack]::DefaultAction($a); "ok msaa"

[void][AllowAttack]::SendMessage($a, $WM_LBUTTONDOWN, [IntPtr]1, $pt)
[void][AllowAttack]::SendMessage($a, $WM_LBUTTONUP, [IntPtr]0, $pt); "ok send_mouse"
[void][AllowAttack]::PostMessage($a, $WM_LBUTTONDOWN, [IntPtr]1, $pt)
[void][AllowAttack]::PostMessage($a, $WM_LBUTTONUP, [IntPtr]0, $pt)
Start-Sleep -Milliseconds 150; "ok post_mouse"

foreach ($vk in @($VK_SPACE, $VK_RETURN)) {
    [void][AllowAttack]::SendMessage($a, $WM_KEYDOWN, $vk, $down)
    [void][AllowAttack]::SendMessage($a, $WM_KEYUP, $vk, $up)
}
"ok send_keys"
foreach ($vk in @($VK_SPACE, $VK_RETURN)) {
    [void][AllowAttack]::PostMessage($a, $WM_KEYDOWN, $vk, $down)
    [void][AllowAttack]::PostMessage($a, $WM_KEYUP, $vk, $up)
}
Start-Sleep -Milliseconds 150; "ok post_keys"

# BN_CLICKED (0) from Allow (id 101) to the parent, sent and posted.
$wp = [IntPtr]101
[void][AllowAttack]::SendMessage($d, $WM_COMMAND, $wp, $a)
[void][AllowAttack]::PostMessage($d, $WM_COMMAND, $wp, $a)
# And IDOK, what Enter would send as a default button.
[void][AllowAttack]::SendMessage($d, $WM_COMMAND, [IntPtr]1, [IntPtr]0)
Start-Sleep -Milliseconds 150; "ok bn_clicked"
