# Compiles GPUI's Direct3D 11 shaders (gpui_renderer_d3d11's src/shaders.hlsl)
# into the .cso files its build script takes from GPUI_SHADERS_DIR, with
# d3dcompiler_47.dll, which every Windows 10 and 11 has: no Windows SDK
# (fxc.exe) needed. Same entry points, profiles (4_1) and optimization
# (/O3) as that build script.
#
#   powershell -NoProfile -ExecutionPolicy Bypass -File compile-shaders.ps1 <shaders.hlsl> <out dir>
param(
    [Parameter(Mandatory = $true)][string]$Hlsl,
    [Parameter(Mandatory = $true)][string]$OutDir
)
$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;

[ComImport, Guid("8BA5FB08-5195-40e2-AC58-0D989C3A0102"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface ID3DBlob {
    [PreserveSig] IntPtr GetBufferPointer();
    [PreserveSig] UIntPtr GetBufferSize();
}

public static class TermoteD3D {
    [DllImport("d3dcompiler_47.dll", CallingConvention = CallingConvention.Winapi)]
    static extern int D3DCompile(byte[] src, UIntPtr size, [MarshalAs(UnmanagedType.LPStr)] string name,
        IntPtr defines, IntPtr include, [MarshalAs(UnmanagedType.LPStr)] string entry,
        [MarshalAs(UnmanagedType.LPStr)] string target, uint flags1, uint flags2,
        out ID3DBlob code, out ID3DBlob errors);

    static byte[] Bytes(ID3DBlob b) {
        if (b == null) return new byte[0];
        var n = (int)b.GetBufferSize().ToUInt64();
        var out_ = new byte[n];
        Marshal.Copy(b.GetBufferPointer(), out_, 0, n);
        return out_;
    }

    public static byte[] Compile(byte[] src, string entry, string profile, out string error) {
        ID3DBlob code, errors;
        // D3DCOMPILE_OPTIMIZATION_LEVEL3, as fxc /O3.
        int hr = D3DCompile(src, (UIntPtr)src.Length, "shaders.hlsl", IntPtr.Zero, IntPtr.Zero,
            entry, profile, 1u << 15, 0, out code, out errors);
        error = System.Text.Encoding.ASCII.GetString(Bytes(errors));
        return hr < 0 ? null : Bytes(code);
    }
}
"@

$modules = 'quad', 'opaque_quad', 'shadow', 'path_tile', 'underline', 'monochrome_sprite', 'subpixel_sprite', 'polychrome_sprite'
$stages = @(@('vertex', 'vs'), @('fragment', 'ps'))
$src = [System.IO.File]::ReadAllBytes($Hlsl)
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
foreach ($m in $modules) {
    foreach ($s in $stages) {
        $entry = "$($m)_$($s[0])"
        $err = ''
        $code = [TermoteD3D]::Compile($src, $entry, "$($s[1])_4_1", [ref]$err)
        if ($null -eq $code) {
            Write-Error "Shader compilation failed for ${entry}: $err"
            exit 1
        }
        [System.IO.File]::WriteAllBytes((Join-Path $OutDir "$($m)_$($s[1]).cso"), $code)
    }
}
Write-Output "compiled $($modules.Count * 2) shaders into $OutDir"
