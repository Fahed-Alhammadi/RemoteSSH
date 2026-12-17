# Native Windows input for the end-to-end run (release.yml, job e2e-windows): things WebDriver cannot reach.
#   winui.ps1 menu "Help" "About RemoteSSH"   opens a menu item of the RemoteSSH window (UI Automation)
#   winui.ps1 keys "^="                       sends keys to the RemoteSSH window (SendKeys syntax)
#   winui.ps1 screen <file.png>               saves the whole screen
#   winui.ps1 dialogs                         prints the title and text of other top-level windows of the app
#   winui.ps1 close-dialog                    presses Enter in the app's message dialog
param([Parameter(Mandatory = $true)][string]$Action, [string[]]$Rest)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms, System.Drawing
$auto = [System.Windows.Automation.AutomationElement]
$tree = [System.Windows.Automation.TreeScope]

function Find-Window([string]$name) {
  $cond = New-Object System.Windows.Automation.PropertyCondition($auto::NameProperty, $name)
  for ($i = 0; $i -lt 50; $i++) {
    $w = $auto::RootElement.FindFirst($tree::Children, $cond)
    if ($w) { return $w }
    Start-Sleep -Milliseconds 200
  }
  throw "window '$name' not found"
}

function Find-Named($parent, [string]$name, $scope = $tree::Descendants) {
  for ($i = 0; $i -lt 25; $i++) {
    $all = $parent.FindAll($scope, [System.Windows.Automation.Condition]::TrueCondition)
    foreach ($e in $all) {
      $n = ($e.Current.Name -replace '&', '') -replace "`t.*$", ''
      if ($n -eq $name) { return $e }
    }
    Start-Sleep -Milliseconds 200
  }
  throw "element '$name' not found"
}

function Focus-App {
  $w = Find-Window 'RemoteSSH'
  $w.SetFocus()
  Start-Sleep -Milliseconds 300
  return $w
}

switch ($Action) {
  'menu' {
    $w = Focus-App
    $top = Find-Named $w $Rest[0]
    $top.GetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern).Expand()
    Start-Sleep -Milliseconds 500
    # The open menu is its own top-level window (#32768); search from the desktop.
    $item = Find-Named $auto::RootElement $Rest[1]
    $item.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
  }
  'keys' {
    Focus-App | Out-Null
    [System.Windows.Forms.SendKeys]::SendWait($Rest[0])
  }
  'screen' {
    $b = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object System.Drawing.Bitmap $b.Width, $b.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($b.Location, [System.Drawing.Point]::Empty, $b.Size)
    $bmp.Save($Rest[0], [System.Drawing.Imaging.ImageFormat]::Png)
    "$($b.Width)x$($b.Height)"
  }
  'dialogs' {
    $pid_ = (Get-Process | Where-Object { $_.MainWindowTitle -eq 'RemoteSSH' } | Select-Object -First 1).Id
    $cond = New-Object System.Windows.Automation.PropertyCondition($auto::ProcessIdProperty, [int]$pid_)
    foreach ($w in $auto::RootElement.FindAll($tree::Children, $cond)) {
      $texts = $w.FindAll($tree::Descendants, (New-Object System.Windows.Automation.PropertyCondition($auto::ControlTypeProperty, [System.Windows.Automation.ControlType]::Text)))
      "$($w.Current.Name): " + (($texts | ForEach-Object { $_.Current.Name }) -join ' | ')
    }
  }
  'close-dialog' {
    [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
  }
  default { throw "unknown action $Action" }
}
