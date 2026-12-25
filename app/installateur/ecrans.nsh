!include "nsDialogs.nsh"
!include "LogicLib.nsh"
!include "WinMessages.nsh"
!define ECRANS "${TAURIDIR}\installateur\ecrans"

; Fenêtre sans cadre Windows : chaque écran est une image, avec des zones cliquables.
; Dimensions de base : 600 x 440, multipliées par $Echelle (100, 125, 150 ou 200 %).
Var Echelle
Var Largeur
Var Hauteur
Var Ecran    ; "accueil" ou "fin"
Var Zone     ; zone sous la souris : "main", "x", "later" ou vide
Var Cadre    ; contrôle qui affiche l'image
Var Image

!macro EXTRAIRE ECHELLE
  ${If} $Echelle == ${ECHELLE}
    File "/oname=$PLUGINSDIR\accueil.bmp" "${ECRANS}\accueil-${ECHELLE}.bmp"
    File "/oname=$PLUGINSDIR\accueil-main.bmp" "${ECRANS}\accueil-main-${ECHELLE}.bmp"
    File "/oname=$PLUGINSDIR\accueil-x.bmp" "${ECRANS}\accueil-x-${ECHELLE}.bmp"
    File "/oname=$PLUGINSDIR\install.bmp" "${ECRANS}\install-${ECHELLE}.bmp"
    File "/oname=$PLUGINSDIR\fin.bmp" "${ECRANS}\fin-${ECHELLE}.bmp"
    File "/oname=$PLUGINSDIR\fin-main.bmp" "${ECRANS}\fin-main-${ECHELLE}.bmp"
    File "/oname=$PLUGINSDIR\fin-x.bmp" "${ECRANS}\fin-x-${ECHELLE}.bmp"
    File "/oname=$PLUGINSDIR\fin-later.bmp" "${ECRANS}\fin-later-${ECHELLE}.bmp"
  ${EndIf}
!macroend

; Valeur de base -> pixels réels.
!macro PX SORTIE VALEUR
  IntOp ${SORTIE} ${VALEUR} * $Echelle
  IntOp ${SORTIE} ${SORTIE} / 100
!macroend

Function fenetreSansCadre
  InitPluginsDir
  ; Échelle d'affichage de Windows (96 points par pouce = 100 %).
  System::Call 'user32::GetDC(p 0) p.r0'
  System::Call 'gdi32::GetDeviceCaps(p r0, i 88) i.r1'
  System::Call 'user32::ReleaseDC(p 0, p r0)'
  System::Call 'user32::GetSystemMetrics(i 1) i.r2' ; hauteur de l'écran
  StrCpy $Echelle 100
  ${If} $1 >= 110
  ${AndIf} $2 >= 640
    StrCpy $Echelle 125
  ${EndIf}
  ${If} $1 >= 135
  ${AndIf} $2 >= 760
    StrCpy $Echelle 150
  ${EndIf}
  ${If} $1 >= 180
  ${AndIf} $2 >= 980
    StrCpy $Echelle 200
  ${EndIf}
  !insertmacro EXTRAIRE 100
  !insertmacro EXTRAIRE 125
  !insertmacro EXTRAIRE 150
  !insertmacro EXTRAIRE 200
  !insertmacro PX $Largeur 600
  !insertmacro PX $Hauteur 440
  ; Style "fenêtre nue", qui reste visible dans la barre des tâches.
  System::Call 'user32::SetWindowLong(p $HWNDPARENT, i -16, i 0x800A0000)'
  System::Call 'user32::GetSystemMetrics(i 0) i.r0'
  System::Call 'user32::GetSystemMetrics(i 1) i.r1'
  IntOp $0 $0 - $Largeur
  IntOp $0 $0 / 2
  IntOp $1 $1 - $Hauteur
  IntOp $1 $1 / 2
  System::Call 'user32::SetWindowPos(p $HWNDPARENT, p 0, i r0, i r1, i $Largeur, i $Hauteur, i 0x24)'
FunctionEnd

; Masque les boutons et textes standard (Entrée et Échap continuent d'agir).
Function masquerStandard
  Push $0
  Push $1
  ${ForEach} $1 1 3 + 1
    GetDlgItem $0 $HWNDPARENT $1
    ShowWindow $0 ${SW_HIDE}
  ${Next}
  ${ForEach} $1 1028 1046 + 1
    ${If} $1 != 1044 ; zone des pages
      GetDlgItem $0 $HWNDPARENT $1
      ShowWindow $0 ${SW_HIDE}
    ${EndIf}
  ${Next}
  GetDlgItem $0 $HWNDPARENT 1256
  ShowWindow $0 ${SW_HIDE}
  Pop $1
  Pop $0
FunctionEnd

; Renvoie dans $Zone la zone cliquable sous la souris.
Function lireZone
  System::Call '*(i 0, i 0) p.r0'
  System::Call 'user32::GetCursorPos(p r0)'
  System::Call 'user32::ScreenToClient(p $HWNDPARENT, p r0)'
  System::Call '*$0(i .r1, i .r2)'
  System::Free $0
  IntOp $1 $1 * 100
  IntOp $1 $1 / $Echelle
  IntOp $2 $2 * 100
  IntOp $2 $2 / $Echelle
  StrCpy $Zone ""
  ${If} $1 >= 552
  ${AndIf} $1 <= 584
  ${AndIf} $2 >= 18
  ${AndIf} $2 <= 50
    StrCpy $Zone "x"
  ${EndIf}
  ${If} $Ecran == "accueil"
    ${If} $1 >= 212
    ${AndIf} $1 <= 388
    ${AndIf} $2 >= 366
    ${AndIf} $2 <= 404
      StrCpy $Zone "main"
    ${EndIf}
  ${Else}
    ${If} $1 >= 200
    ${AndIf} $1 <= 400
    ${AndIf} $2 >= 364
    ${AndIf} $2 <= 402
      StrCpy $Zone "main"
    ${EndIf}
    ${If} $1 >= 250
    ${AndIf} $1 <= 350
    ${AndIf} $2 >= 411
    ${AndIf} $2 <= 430
      StrCpy $Zone "later"
    ${EndIf}
  ${EndIf}
FunctionEnd

Function montrerImage
  ${If} $Image != ""
    ${NSD_FreeImage} $Image
  ${EndIf}
  ${If} $Zone == ""
    ${NSD_SetImage} $Cadre "$PLUGINSDIR\$Ecran.bmp" $Image
  ${Else}
    ${NSD_SetImage} $Cadre "$PLUGINSDIR\$Ecran-$Zone.bmp" $Image
  ${EndIf}
FunctionEnd

Var ZoneAffichee
Function survol
  Call lireZone
  ${If} $Zone != $ZoneAffichee
    StrCpy $ZoneAffichee $Zone
    Call montrerImage
  ${EndIf}
FunctionEnd

Function clic
  Pop $0
  Call lireZone
  ${If} $Zone == "main"
    ${If} $Ecran == "fin"
      Exec '"$INSTDIR\${MAINBINARYNAME}.exe"'
    ${EndIf}
    SendMessage $HWNDPARENT ${WM_COMMAND} 1 0
  ${ElseIf} $Zone == "later"
    SendMessage $HWNDPARENT ${WM_COMMAND} 1 0
  ${ElseIf} $Zone == "x"
    ${If} $Ecran == "fin"
      SendMessage $HWNDPARENT ${WM_COMMAND} 1 0
    ${Else}
      SendMessage $HWNDPARENT ${WM_CLOSE} 0 0
    ${EndIf}
  ${Else}
    ; Ailleurs : on déplace la fenêtre.
    System::Call 'user32::ReleaseCapture()'
    SendMessage $HWNDPARENT 0xA1 2 0
  ${EndIf}
FunctionEnd

Function pageDessinee
  nsDialogs::Create 1018
  Pop $1
  ${If} $1 == error
    Abort
  ${EndIf}
  System::Call 'user32::SetWindowPos(p r1, p 0, i 0, i 0, i $Largeur, i $Hauteur, i 0x40)'
  nsDialogs::CreateControl STATIC 0x5000010E 0 0 0 $Largeur $Hauteur ""
  Pop $Cadre
  StrCpy $Image ""
  StrCpy $Zone ""
  StrCpy $ZoneAffichee ""
  Call montrerImage
  ${NSD_OnClick} $Cadre clic
  ${NSD_CreateTimer} survol 60
  Call masquerStandard
  nsDialogs::Show
FunctionEnd

Function pageAccueil
  Call SkipIfPassive
  StrCpy $Ecran "accueil"
  Call pageDessinee
FunctionEnd

Function pageFin
  Call SkipIfPassive
  StrCpy $Ecran "fin"
  Call pageDessinee
FunctionEnd

Function quitterPage
  ${NSD_KillTimer} survol
FunctionEnd

Function habillerInstallation
  FindWindow $0 "#32770" "" $HWNDPARENT
  System::Call 'user32::SetWindowPos(p r0, p 0, i 0, i 0, i $Largeur, i $Hauteur, i 0x40)'
  ; Texte d'état, bouton "Détails" et journal : masqués.
  GetDlgItem $1 $0 1006
  ShowWindow $1 ${SW_HIDE}
  GetDlgItem $1 $0 1016
  ShowWindow $1 ${SW_HIDE}
  GetDlgItem $1 $0 1027
  ShowWindow $1 ${SW_HIDE}
  ; Image de fond, placée derrière la barre de progression.
  System::Call 'user32::CreateWindowExW(i 0, w "STATIC", w "", i 0x5400000E, i 0, i 0, i $Largeur, i $Hauteur, p r0, p 0, p 0, p 0) p.r1'
  System::Call 'user32::LoadImageW(p 0, w "$PLUGINSDIR\install.bmp", i 0, i 0, i 0, i 0x10) p.r2'
  SendMessage $1 0x172 0 $2
  System::Call 'user32::SetWindowPos(p r1, p 1, i 0, i 0, i 0, i 0, i 0x13)'
  ; Barre de progression : sans relief, ivoire sur noir, dans le rail dessiné.
  GetDlgItem $3 $0 1004
  System::Call 'uxtheme::SetWindowTheme(p r3, w " ", w " ")'
  System::Call 'user32::SetWindowLong(p r3, i -20, i 0)'
  System::Call 'user32::SetWindowLong(p r3, i -16, i 0x50000001)'
  SendMessage $3 0x409 0 0x00CCE0E8
  SendMessage $3 0x2001 0 0x00060505
  !insertmacro PX $4 149
  !insertmacro PX $5 377
  !insertmacro PX $6 302
  !insertmacro PX $7 8
  System::Call 'user32::SetWindowPos(p r3, p 0, i r4, i r5, i r6, i r7, i 0x60)'
  Call masquerStandard
FunctionEnd

Function .onInstFailed
  MessageBox MB_OK|MB_ICONEXCLAMATION "L'installation de ${PRODUCTNAME} a été interrompue. Vérifie ta connexion internet, puis relance l'installateur." /SD IDOK
  Quit
FunctionEnd
