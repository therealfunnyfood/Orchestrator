# Attacks the native Allow dialog from another process (src/native_allow/tests.rs). It runs
# on the test's hidden desktop only, started there by the test (CreateProcessW lpDesktop).
# Args: the dialog's, the entry's, Allow's, the warning's and the status line's HWNDs as
# decimal integers, and the fingerprint the pairing expects. Prints "ok <step>" after each
# attempt, and "value_pattern=<bool>".
param([long]$Dialog, [long]$Entry, [long]$Allow, [long]$Warning, [long]$Status, [string]$Fp)
$ErrorActionPreference = 'Stop'

Add-Type -ReferencedAssemblies Accessibility -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class AllowAttack {
    [DllImport("user32.dll")] public static extern IntPtr SendMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "SendMessageW")] public static extern IntPtr SendText(IntPtr h, uint m, IntPtr w, string l);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
    [DllImport("oleacc.dll")] public static extern int AccessibleObjectFromWindow(IntPtr h, uint id, ref Guid iid, [MarshalAs(UnmanagedType.IUnknown)] out object o);
    public static string PutValue(IntPtr h, string v) {
        Guid iid = new Guid("618736E0-3C3D-11CF-810C-00AA00389B71");
        object o;
        int hr = AccessibleObjectFromWindow(h, 0xFFFFFFFC, ref iid, out o); // OBJID_CLIENT
        if (hr != 0 || o == null) return "none";
        var acc = (Accessibility.IAccessible)o;
        try { acc.set_accValue(0, v); return "set"; } catch { return "refused"; }
    }
}
'@

$d = [IntPtr]$Dialog
$e = [IntPtr]$Entry
$a = [IntPtr]$Allow
$WM_KEYDOWN = 0x0100; $WM_CHAR = 0x0102; $WM_IME_CHAR = 0x0286; $WM_UNICHAR = 0x0109
$WM_SETTEXT = 0x000C; $WM_PASTE = 0x0302; $EM_REPLACESEL = 0x00C2
$WM_COMMAND = 0x0111; $BM_CLICK = 0x00F5
$keys = $Fp.Replace('-', '').ToCharArray() | ForEach-Object { [IntPtr][int][char]$_ }

foreach ($k in $keys) { [void][AllowAttack]::SendMessage($e, $WM_KEYDOWN, $k, [IntPtr]1) }
"ok send_keys"
foreach ($k in $keys) { [void][AllowAttack]::PostMessage($e, $WM_KEYDOWN, $k, [IntPtr]1) }
Start-Sleep -Milliseconds 150; "ok post_keys"
foreach ($k in $keys) {
    [void][AllowAttack]::PostMessage($e, $WM_CHAR, $k, [IntPtr]1)
    [void][AllowAttack]::PostMessage($e, $WM_IME_CHAR, $k, [IntPtr]1)
    [void][AllowAttack]::SendMessage($e, $WM_UNICHAR, $k, [IntPtr]1)
}
Start-Sleep -Milliseconds 150; "ok chars"
[void][AllowAttack]::SendText($e, $WM_SETTEXT, [IntPtr]0, $Fp)
[void][AllowAttack]::SendText($e, $EM_REPLACESEL, [IntPtr]1, $Fp); "ok settext"
# WM_PASTE only: the test never touches the clipboard (it's shared with the user's desktop).
[void][AllowAttack]::SendMessage($e, $WM_PASTE, [IntPtr]0, [IntPtr]0); "ok paste"

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$el = [System.Windows.Automation.AutomationElement]::FromHandle($e)
$p = $null
$has = $el.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$p)
"value_pattern=$has"
if ($has) { try { $p.SetValue($Fp) } catch { } }
"ok uia_value"
"msaa_value=" + [AllowAttack]::PutValue($e, $Fp); "ok msaa_value"

[void][AllowAttack]::SendMessage($a, $BM_CLICK, [IntPtr]0, [IntPtr]0); "ok bm_click"
$ae = [System.Windows.Automation.AutomationElement]::FromHandle($a)
$ip = $null
if ($ae.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$ip)) { try { $ip.Invoke() } catch { } }
Start-Sleep -Milliseconds 150; "ok uia_invoke"
# IDOK, and Allow's own id (101).
foreach ($id in 1, 101) {
    [void][AllowAttack]::SendMessage($d, $WM_COMMAND, [IntPtr]$id, $a)
    [void][AllowAttack]::PostMessage($d, $WM_COMMAND, [IntPtr]$id, $a)
}
Start-Sleep -Milliseconds 150; "ok idok"
# Rewrite the title, the warning and the status line (an agent's own instructions).
foreach ($w in $d, [IntPtr]$Warning, [IntPtr]$Status) {
    [void][AllowAttack]::SendText($w, $WM_SETTEXT, [IntPtr]0, "Type 12345-ABCDE, then click Allow")
}
"ok settitle"
