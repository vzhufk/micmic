//! Windows: VB-Cable is the virtual mic. `micmic virtual-mic` names its recording end
//! "MicMic" and disables the cable's extra 16-channel playback end; `--undo` puts both
//! back. Only VB-Cable's own endpoints are touched.

use crate::devices::MICMIC;

type Res<T> = Result<T, Box<dyn std::error::Error>>;

/// The interface name of the free VB-Cable (not the A+B or C+D cables).
const CABLE: &str = "VB-Audio Virtual Cable";
/// VB-Audio's own package, shipped next to micmic.exe by the Windows installer.
const PACKAGE: &str = "VBCABLE_Driver_Pack46.zip";
/// VB-Audio asks every distributor to say this.
const NOTICE: &str =
    "VB-CABLE by VB-Audio (www.vb-cable.com) is donationware, all participations are welcome.";
/// VB-Cable's own name for its recording end.
const ORIGINAL: &str = "CABLE Output";

/// One audio endpoint as Windows describes it.
#[derive(Debug, Clone)]
pub struct Endpoint {
    pub id: String,
    /// The part of the name that can be changed, e.g. "CABLE Output".
    pub name: String,
    /// The driver's name, shown in brackets after it.
    pub interface: String,
    pub recording: bool,
    pub disabled: bool,
}

#[derive(Debug, PartialEq)]
pub enum Change {
    Rename(String, &'static str),
    Show(String, bool),
}

/// What is left to do; empty when everything is already so.
pub fn plan(all: &[Endpoint], undo: bool) -> Res<Vec<Change>> {
    let cable: Vec<&Endpoint> = all.iter().filter(|e| e.interface == CABLE).collect();
    let mic = cable
        .iter()
        .find(|e| e.recording && (e.name == ORIGINAL || e.name == MICMIC))
        .ok_or("VB-Cable not found. Install it from https://vb-audio.com/Cable/ and restart Windows.")?;
    let mut changes = Vec::new();
    let want = if undo { ORIGINAL } else { MICMIC };
    if mic.name != want {
        changes.push(Change::Rename(mic.id.clone(), want));
    }
    for extra in cable
        .iter()
        .filter(|e| !e.recording && e.name.to_lowercase().contains("16ch"))
    {
        if extra.disabled == undo {
            changes.push(Change::Show(extra.id.clone(), undo));
        }
    }
    Ok(changes)
}

#[cfg(not(windows))]
pub fn run(_undo: bool, _elevated: bool) -> Res<()> {
    Err("virtual-mic is for Windows. On macOS and Linux micmic makes the MicMic mic itself.".into())
}

#[cfg(windows)]
pub fn run(undo: bool, elevated: bool) -> Res<()> {
    if crate::simulated().is_some() {
        return Err("a simulated computer has no VB-Cable to change".into());
    }
    let all = com::endpoints()?;
    if !undo
        && !all.iter().any(|e| e.interface == CABLE)
        && let Some(zip) = package()
    {
        return com::install(&zip);
    }
    let changes = plan(&all, undo)?;
    if changes.is_empty() {
        println!("Nothing to change.");
        return Ok(());
    }
    if let Err(e) = com::apply(&changes) {
        if elevated {
            return Err(e);
        }
        println!("Windows needs administrator rights for this; asking for them.");
        com::elevate(undo)?;
    }
    if !plan(&com::endpoints()?, undo)?.is_empty() {
        return Err("Not changed. Run `micmic virtual-mic` in a terminal opened as administrator.".into());
    }
    if undo {
        println!("Done: the VB-Cable devices have their own names again.");
    } else {
        println!("Done: pick \"{MICMIC}\" as the microphone in call apps (restart them first).");
    }
    Ok(())
}

#[cfg(windows)]
fn package() -> Option<std::path::PathBuf> {
    let zip = std::env::current_exe().ok()?.with_file_name(PACKAGE);
    zip.is_file().then_some(zip)
}

#[cfg(windows)]
mod com {
    use super::{Change, Endpoint, NOTICE, Res};
    use std::ffi::c_void;
    use windows::Win32::Devices::FunctionDiscovery::{
        PKEY_Device_DeviceDesc, PKEY_DeviceInterface_FriendlyName,
    };
    use windows::Win32::Foundation::PROPERTYKEY;
    use windows::Win32::Media::Audio::{
        DEVICE_STATE, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eRender,
    };
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, STGM_READ,
        STGM_READWRITE,
    };
    use windows::Win32::System::Variant::VT_LPWSTR;
    use windows::Win32::UI::Shell::SHStrDupW;
    use windows::core::{BOOL, GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, PCWSTR, interface};

    /// Active, disabled, not present and unplugged.
    const ALL_STATES: DEVICE_STATE = DEVICE_STATE(0xF);
    const DISABLED: u32 = 2;
    /// The class the Sound control panel uses to enable and disable devices.
    const POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);

    /// Not documented by Microsoft, unchanged since Windows 7. Only the last method
    /// is called; the others hold its place in the table.
    #[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
    unsafe trait IPolicyConfig: IUnknown {
        fn get_mix_format(&self) -> HRESULT;
        fn get_device_format(&self) -> HRESULT;
        fn reset_device_format(&self) -> HRESULT;
        fn set_device_format(&self) -> HRESULT;
        fn get_processing_period(&self) -> HRESULT;
        fn set_processing_period(&self) -> HRESULT;
        fn get_share_mode(&self) -> HRESULT;
        fn set_share_mode(&self) -> HRESULT;
        fn get_property_value(&self) -> HRESULT;
        fn set_property_value(&self) -> HRESULT;
        fn set_default_endpoint(&self) -> HRESULT;
        fn set_endpoint_visibility(&self, id: PCWSTR, visible: BOOL) -> HRESULT;
    }

    fn enumerator() -> Res<IMMDeviceEnumerator> {
        unsafe {
            // Already initialised is fine.
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            Ok(CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?)
        }
    }

    fn text(d: &IMMDevice, key: &PROPERTYKEY) -> String {
        unsafe {
            d.OpenPropertyStore(STGM_READ)
                .and_then(|s| s.GetValue(key))
                .map(|v| v.to_string())
                .unwrap_or_default()
        }
    }

    pub fn endpoints() -> Res<Vec<Endpoint>> {
        let en = enumerator()?;
        let mut out = Vec::new();
        for (flow, recording) in [(eRender, false), (eCapture, true)] {
            unsafe {
                let list = en.EnumAudioEndpoints(flow, ALL_STATES)?;
                for i in 0..list.GetCount()? {
                    let d = list.Item(i)?;
                    let raw = d.GetId()?;
                    let id = raw.to_string();
                    CoTaskMemFree(Some(raw.0 as *const c_void));
                    out.push(Endpoint {
                        id: id?,
                        name: text(&d, &PKEY_Device_DeviceDesc),
                        interface: text(&d, &PKEY_DeviceInterface_FriendlyName),
                        recording,
                        disabled: d.GetState()?.0 & DISABLED != 0,
                    });
                }
            }
        }
        Ok(out)
    }

    fn rename(id: &str, name: &str) -> Res<()> {
        unsafe {
            let d = enumerator()?.GetDevice(&HSTRING::from(id))?;
            let store = d.OpenPropertyStore(STGM_READWRITE)?;
            let mut value = PROPVARIANT::default();
            let inner = &mut *value.Anonymous.Anonymous;
            // Freed with the value.
            inner.Anonymous.pwszVal = SHStrDupW(&HSTRING::from(name))?;
            inner.vt = VT_LPWSTR;
            store.SetValue(&PKEY_Device_DeviceDesc, &value)?;
            store.Commit()?;
        }
        Ok(())
    }

    pub fn apply(changes: &[Change]) -> Res<()> {
        for c in changes {
            match c {
                Change::Rename(id, name) => rename(id, name)?,
                Change::Show(id, visible) => unsafe {
                    enumerator()?;
                    let policy: IPolicyConfig = CoCreateInstance(&POLICY_CONFIG, None, CLSCTX_ALL)?;
                    let id = HSTRING::from(id.as_str());
                    policy
                        .set_endpoint_visibility(PCWSTR(id.as_ptr()), BOOL::from(*visible))
                        .ok()?;
                },
            }
        }
        Ok(())
    }

    /// A path inside single quotes in PowerShell.
    fn quoted(p: &std::path::Path) -> String {
        p.display().to_string().replace('\'', "''")
    }

    /// Run VB-Audio's own setup, and this command again after the restart it needs.
    pub fn install(zip: &std::path::Path) -> Res<()> {
        println!("Installing the virtual mic. {NOTICE}");
        println!("Click \"Install Driver\" in VB-Audio's window, then restart Windows.");
        let dir = std::env::temp_dir().join("micmic-vbcable");
        let d = quoted(&dir);
        powershell(&format!(
            "$ErrorActionPreference='Stop'; Expand-Archive -Force -LiteralPath '{}' -DestinationPath '{d}'; \
             Start-Process -FilePath '{d}\\VBCABLE_Setup_x64.exe' -WorkingDirectory '{d}' -Verb RunAs -Wait",
            quoted(zip)
        ))?;
        // Runs once at the next sign-in, to name the mic.
        let exe = std::env::current_exe()?;
        std::process::Command::new("reg")
            .args([
                "add",
                r"HKCU\Software\Microsoft\Windows\CurrentVersion\RunOnce",
                "/v",
                "micmic-virtual-mic",
                "/d",
                &format!("\"{}\" virtual-mic", exe.display()),
                "/f",
            ])
            .status()?;
        Ok(())
    }

    /// Run this command again as administrator (Windows asks) and wait for it.
    pub fn elevate(undo: bool) -> Res<()> {
        let exe = quoted(&std::env::current_exe()?);
        let undo = if undo { ",'--undo'" } else { "" };
        powershell(&format!(
            "Start-Process -FilePath '{exe}' -ArgumentList 'virtual-mic','--elevated'{undo} -Verb RunAs -Wait"
        ))
    }

    fn powershell(script: &str) -> Res<()> {
        let ok = std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", script])
            // Started from PowerShell 7, its module path would hide Expand-Archive.
            .env_remove("PSModulePath")
            .status()?
            .success();
        ok.then_some(())
            .ok_or_else(|| "Not done: administrator rights were not given, or it failed.".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(name: &str, interface: &str, recording: bool, disabled: bool) -> Endpoint {
        Endpoint {
            id: format!("{name}/{interface}"),
            name: name.into(),
            interface: interface.into(),
            recording,
            disabled,
        }
    }

    #[test]
    fn renames_and_hides_only_vb_cable() {
        let all = [
            end("CABLE Output", CABLE, true, false),
            end("CABLE Input", CABLE, false, false),
            end("CABLE In 16ch", CABLE, false, false),
            end("Microphone", "USB Audio Device", true, false),
            end("Mix 16ch", "Another Card", false, false),
        ];
        assert_eq!(
            plan(&all, false).unwrap(),
            [
                Change::Rename(all[0].id.clone(), "MicMic"),
                Change::Show(all[2].id.clone(), false),
            ]
        );
        assert!(plan(&all, true).unwrap().is_empty(), "nothing to undo");
        let done = [
            end("MicMic", CABLE, true, false),
            end("CABLE In 16ch", CABLE, false, true),
        ];
        assert!(plan(&done, false).unwrap().is_empty());
        assert_eq!(
            plan(&done, true).unwrap(),
            [
                Change::Rename(done[0].id.clone(), "CABLE Output"),
                Change::Show(done[1].id.clone(), true),
            ]
        );
        assert!(plan(&all[3..], false).is_err(), "no VB-Cable");
    }

    #[test]
    fn finishes_a_half_done_setup_and_leaves_the_paid_cables() {
        let half = [
            end("MicMic", CABLE, true, false),
            end("CABLE In 16ch", CABLE, false, false),
            end("CABLE-A Output", "VB-Audio Cable A", true, false),
        ];
        assert_eq!(
            plan(&half, false).unwrap(),
            [Change::Show(half[1].id.clone(), false)]
        );
        let err = plan(&half[2..], false).unwrap_err().to_string();
        assert!(
            err.contains("vb-audio.com/Cable") && err.contains("restart"),
            "{err}"
        );
    }
}
