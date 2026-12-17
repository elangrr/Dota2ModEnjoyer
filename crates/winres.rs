use std::path::{Path, PathBuf};
use std::process::Command;

fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn rc_path(path: &Path) -> String {
    path.display().to_string().replace('\\', "/").replace('"', "\"\"")
}

fn rc_text(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\"\"")
}

fn empty_coff_object(arch: &str) -> Option<[u8; 20]> {
    let machine = match arch {
        "x86_64" => [0x64, 0x86],
        "x86" => [0x4c, 0x01],
        "aarch64" => [0x64, 0xaa],
        _ => return None,
    };
    let mut bytes = [0u8; 20];
    bytes[0] = machine[0];
    bytes[1] = machine[1];
    Some(bytes)
}

fn embed(file: &str, description: &str, icon: Option<&Path>, gui: bool) {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../winres.rs");
    println!("cargo:rerun-if-env-changed=PATH");
    if let Some(icon) = icon {
        println!("cargo:rerun-if-changed={}", icon.display());
    }
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("gnu") {
        return;
    }

    let out = PathBuf::from(std::env::var("OUT_DIR").expect("cargo sets OUT_DIR"));
    let version = std::env::var("CARGO_PKG_VERSION").expect("cargo sets the version");
    let mut parts = version.split(['.', '-', '+']).map(|part| part.parse::<u16>().unwrap_or(0));
    let major = parts.next().unwrap_or(0);
    let minor = parts.next().unwrap_or(0);
    let patch = parts.next().unwrap_or(0);
    let numbers = format!("{major},{minor},{patch},0");

    println!("cargo:rustc-link-arg-bins=-Wl,--tsaware");
    println!("cargo:rustc-link-arg-bins=-Wl,--major-os-version=6");
    println!("cargo:rustc-link-arg-bins=-Wl,--minor-os-version=0");
    println!("cargo:rustc-link-arg-bins=-Wl,--major-subsystem-version=6");
    println!("cargo:rustc-link-arg-bins=-Wl,--minor-subsystem-version=0");
    println!("cargo:rustc-link-arg-bins=-Wl,--major-image-version={major}");
    println!("cargo:rustc-link-arg-bins=-Wl,--minor-image-version={minor}");

    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let manifest_line = if let Some(stub) = empty_coff_object(&arch) {
        std::fs::write(out.join("default-manifest.o"), stub).expect("the build folder can be written to");

        let raw_name = file.strip_suffix(".exe").or_else(|| file.strip_suffix(".EXE")).unwrap_or(file);
        let assembly_name = xml_escape(&raw_name.replace(' ', ""));
        let xml_description = xml_escape(description);
        let dpi = if gui {
            concat!(
                "\n      <dpiAware xmlns=\"http://schemas.microsoft.com/SMI/2005/WindowsSettings\">true/pm</dpiAware>",
                "\n      <dpiAwareness xmlns=\"http://schemas.microsoft.com/SMI/2016/WindowsSettings\">PerMonitorV2, PerMonitor</dpiAwareness>",
            )
        } else {
            ""
        };
        let manifest_xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="{major}.{minor}.{patch}.0" processorArchitecture="*" name="{assembly_name}" type="win32"/>
  <description>{xml_description}</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
      <supportedOS Id="{{1f676c76-80e1-4239-95bb-83d0f6d0da78}}"/>
      <supportedOS Id="{{4a2f28e3-53b9-4441-ba9c-d69d4a4a6e38}}"/>
      <supportedOS Id="{{35138b9a-5d96-4fbd-8e2d-a2440225f93a}}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>{dpi}
    </windowsSettings>
  </application>
</assembly>
"#
        );
        let manifest_path = out.join("app.manifest");
        std::fs::write(&manifest_path, manifest_xml).expect("the build folder can be written to");
        Some(format!("1 24 \"{}\"\n", rc_path(&manifest_path)))
    } else {
        None
    };

    let icon_line = icon.map(|icon| format!("1 ICON \"{}\"\n", rc_path(icon))).unwrap_or_default();
    let manifest_rc = manifest_line.as_deref().unwrap_or("");
    let rc_description = rc_text(description);
    let rc_version = rc_text(&version);
    let rc_file = rc_text(file);
    let script = format!(
        r#"#pragma code_page(65001)
LANGUAGE 9, 1
{icon_line}{manifest_rc}1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "Fluxen"
      VALUE "FileDescription", "{rc_description}"
      VALUE "FileVersion", "{rc_version}"
      VALUE "InternalName", "{rc_file}"
      VALUE "LegalCopyright", "Copyright (C) 2026 Fluxen. GNU General Public License, version 3 or later."
      VALUE "OriginalFilename", "{rc_file}"
      VALUE "ProductName", "Dota 2 Mod Enjoyer"
      VALUE "ProductVersion", "{rc_version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let (source, compiled) = (out.join("about.rc"), out.join("about.o"));
    std::fs::write(&source, script).expect("the build folder can be written to");
    let done = Command::new("windres")
        .arg("--use-temp-file")
        .arg("--input")
        .arg(&source)
        .arg("--output")
        .arg(&compiled)
        .arg("--output-format=coff")
        .status();
    match done {
        Ok(status) if status.success() => {
            println!("cargo:rustc-link-arg-bins={}", compiled.display().to_string().replace('\\', "/"));
            if manifest_line.is_some() {
                let mut out_dir = out.display().to_string().replace('\\', "/");
                if !out_dir.ends_with('/') {
                    out_dir.push('/');
                }
                println!("cargo:rustc-link-arg-bins=-B{out_dir}");
            }
        }
        Ok(status) => println!("cargo:warning=windres failed ({status}): {file} is built without its details and its icon"),
        Err(_) => println!("cargo:warning=windres was not found: {file} is built without its details and its icon"),
    }
}
