# Faux jeu : une fenêtre noire en plein écran, rangée comme un jeu Steam. Il ne consomme rien.
$dossier = "C:\jeux\steamapps\common\Jeu d'essai"
New-Item -ItemType Directory -Force $dossier | Out-Null
$code = @"
using System; using System.Drawing; using System.Windows.Forms;
static class Jeu {
  [STAThread] static void Main() {
    var f = new Form { FormBorderStyle = FormBorderStyle.None, StartPosition = FormStartPosition.Manual, Bounds = Screen.PrimaryScreen.Bounds, BackColor = Color.Black, Text = "Jeu d'essai", TopMost = true };
    f.Shown += (s, e) => f.Activate();
    Application.Run(f);
  }
}
"@
Add-Type -TypeDefinition $code -OutputAssembly "$dossier\jeu.exe" -OutputType WindowsApplication -ReferencedAssemblies System.Windows.Forms, System.Drawing
if (Test-Path "$dossier\jeu.exe") { "jeu prêt" } else { exit 1 }
