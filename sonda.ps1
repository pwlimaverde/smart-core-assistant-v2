Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
[ComImport, Guid("B7C82D61-FBE8-4B47-9B27-6C0D2E0DE0A3"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IErro { uint Inicio(); uint Tamanho(); }
[ComImport, Guid("803E3BD4-2828-4410-8290-418D1D73C762"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IErros { [PreserveSig] int Next(out IErro e); }
[ComImport, Guid("B6FD0B71-E2BC-4653-8D05-F197E412770B"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface ICorretor {
  [return: MarshalAs(UnmanagedType.LPWStr)] string Idioma();
  IErros Check([MarshalAs(UnmanagedType.LPWStr)] string t);
}
[ComImport, Guid("8E018A9D-2415-4677-BF08-794EA61F94BB"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IFabrica {
  [return: MarshalAs(UnmanagedType.Interface)] object Idiomas();
  [return: MarshalAs(UnmanagedType.Bool)] bool Suporta([MarshalAs(UnmanagedType.LPWStr)] string i);
  ICorretor Criar([MarshalAs(UnmanagedType.LPWStr)] string i);
}
public static class Sonda {
  public static string Ver(string idioma, string texto) {
    var f = (IFabrica)Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("7AB36653-1796-484B-BDFA-E74F1DB7C1DC")));
    if (!f.Suporta(idioma)) return idioma + " sem suporte";
    var erros = f.Criar(idioma).Check(texto);
    var s = idioma + " erros:"; IErro e;
    while (erros.Next(out e) == 0 && e != null) s += " [" + texto.Substring((int)e.Inicio(), (int)e.Tamanho()) + "]";
    return s;
  }
}
'@
$t = 'N' + [char]0xE3 + 'o recebi o pagamemto'
foreach ($i in 'en-US', 'pt-BR') { Write-Host "$(Get-Date -f HH:mm:ss) $([Sonda]::Ver($i, $t))" }
