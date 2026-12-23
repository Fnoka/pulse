# État de la barre de Jarvis vue par Windows : visible, au premier plan, taille, place. Avec « -photo », une petite image du haut de l'écran.
param([string]$titre = "Jarvis", [switch]$photo)
Add-Type @"
using System; using System.Runtime.InteropServices; using System.Text;
public class Vue {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int l, t, r, b; }
  public delegate bool F(IntPtr h, IntPtr p);
  [DllImport("user32.dll")] public static extern bool EnumWindows(F f, IntPtr p);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
  public static string Titre(IntPtr h) { var s = new StringBuilder(200); GetWindowText(h, s, 200); return s.ToString(); }
  public static IntPtr Trouver(string titre) { IntPtr x = IntPtr.Zero; EnumWindows((h, p) => { if (Titre(h) == titre) { x = h; return false; } return true; }, IntPtr.Zero); return x; }
}
"@
$h = [Vue]::Trouver($titre); $r = New-Object Vue+R; $null = [Vue]::GetWindowRect($h, [ref]$r); $f = [Vue]::GetForegroundWindow()
@{ visible = [Vue]::IsWindowVisible($h); active = ($f -eq $h); devant = [Vue]::Titre($f); x = $r.l; y = $r.t; l = $r.r - $r.l; h = $r.b - $r.t } | ConvertTo-Json -Compress
if ($photo) {
  Add-Type -AssemblyName System.Drawing, System.Windows.Forms
  $e = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $b = New-Object Drawing.Bitmap $e.Width, ([int]($e.Height * 0.6))
  $g = [Drawing.Graphics]::FromImage($b); $g.CopyFromScreen(0, 0, 0, 0, $b.Size); $g.Dispose()
  $m = New-Object IO.MemoryStream; $b.Save($m, [Drawing.Imaging.ImageFormat]::Jpeg)
  [Convert]::ToBase64String($m.ToArray()) -split '(.{300})' | Where-Object { $_ } | ForEach-Object { "PHOTO|$_" }
}
