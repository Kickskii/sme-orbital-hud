#![allow(non_snake_case)]

use std::collections::HashMap;
use std::mem::zeroed;

use image::ImageFormat;
use windows::Win32::System::Com::{
    CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
    IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET,
};
use windows::Win32::System::Ole::IEnumVARIANT;
use windows::Win32::System::Variant::{VARIANT, VT_UNKNOWN};
use windows::core::{BSTR, GUID, HRESULT, IUnknown, Interface, interface};

// CLSID of TDx.ProfileServer.Manager (3DxProfileServer.exe LocalServer32)
const CLSID_PROFILE_MANAGER: GUID = GUID::from_u128(0xa4231b76_79dd_4e1e_84eb_5684d74768e6);

#[interface("9311fdf5-70f0-4e4d-a752-a527bb13b671")]
unsafe trait IManager: IUnknown {
    unsafe fn get_ActiveProfile(
        &self,
        device: VARIANT,
        retval: *mut Option<IDeviceProfile>,
    ) -> HRESULT;
    unsafe fn get_Appcfgs(&self, retval: *mut Option<IUnknown>) -> HRESULT;
    unsafe fn get_Appcfg(&self, id: BSTR, retval: *mut Option<IAppcfg>) -> HRESULT;
}

#[interface("5bcebcee-7088-45fe-8177-ed2d9ec3c384")]
unsafe trait IAppcfg: IUnknown {
    unsafe fn get_Id(&self, retval: *mut BSTR) -> HRESULT;
    unsafe fn get_ButtonBanks(&self, retval: *mut Option<IUnknown>) -> HRESULT;
    unsafe fn get_DeviceProfile(
        &self,
        device: VARIANT,
        button_bank: BSTR,
        retval: *mut Option<IDeviceProfile>,
    ) -> HRESULT;
}

#[interface("bb62c68d-f81f-40e5-87ab-8db0e6108942")]
unsafe trait IDeviceProfile: IUnknown {
    unsafe fn get_Id(&self, retval: *mut BSTR) -> HRESULT;
    unsafe fn get_Title(&self, retval: *mut BSTR) -> HRESULT;
    unsafe fn get_ButtonAssignments(&self, retval: *mut Option<IAssignments>) -> HRESULT;
    unsafe fn get_BankButtonAssignments(
        &self,
        bank_name: BSTR,
        retval: *mut Option<IAssignments>,
    ) -> HRESULT;
    unsafe fn get_Image(&self, desired_size: i32, retval: *mut Option<IUnknown>) -> HRESULT;
    unsafe fn get_MenuAssignments(
        &self,
        menu_name: BSTR,
        retval: *mut Option<IUnknown>,
    ) -> HRESULT;
    unsafe fn get_HashCode(&self, retval: *mut i32) -> HRESULT;
}

#[interface("9ef7caae-97c5-4cff-ad3d-e2853f7e6059")]
unsafe trait IAssignments: IUnknown {
    unsafe fn get_enumerator(&self, retval: *mut Option<IUnknown>) -> HRESULT;
    unsafe fn get_Item(&self, index: i32, retval: *mut Option<IButton>) -> HRESULT;
    unsafe fn get_Count(&self, retval: *mut i32) -> HRESULT;
}

#[interface("abf3af7e-2a8c-4923-9c4f-53f78c5eb65b")]
unsafe trait IButton: IUnknown {
    unsafe fn get_V3DK(&self, retval: *mut BSTR) -> HRESULT;
    unsafe fn get_Text(&self, retval: *mut BSTR) -> HRESULT;
    unsafe fn get_Image(&self, desired_size: i32, retval: *mut Option<IUnknown>) -> HRESULT;
    unsafe fn get_ActionID(&self, retval: *mut BSTR) -> HRESULT;
}

#[derive(Debug, Clone)]
pub struct DecodedRgba {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct ComButtonData {
    pub label: String,
    pub raw_icon: Option<DecodedRgba>,
}

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct ComProfileSnapshot {
    pub id: String,
    pub title: String,
    pub hash_code: i32,
    pub app_icon: Option<DecodedRgba>,
    pub buttons: HashMap<String, ComButtonData>,
}

pub struct ProfileComClient {
    initialized: bool,
    manager: Option<IManager>,
}

impl ProfileComClient {
    pub fn new() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let initialized = hr.is_ok();
        let manager = unsafe {
            CoCreateInstance::<_, IManager>(&CLSID_PROFILE_MANAGER, None, CLSCTX_LOCAL_SERVER).ok()
        };
        Self {
            initialized,
            manager,
        }
    }

    pub fn is_connected(&self) -> bool {
        self.manager.is_some()
    }

    pub fn reconnect(&mut self) {
        if self.manager.is_none() {
            self.manager = unsafe {
                CoCreateInstance::<_, IManager>(&CLSID_PROFILE_MANAGER, None, CLSCTX_LOCAL_SERVER)
                    .ok()
            };
        }
    }

    pub fn read_active_profile(&mut self, product_id: &str) -> Result<ComProfileSnapshot, String> {
        self.reconnect();
        let Some(mgr) = &self.manager else {
            return Err("3DxProfileServer COM unavailable".to_string());
        };

        let dev_var = VARIANT::from(product_id);
        let mut dev_prof: Option<IDeviceProfile> = None;
        let hr = unsafe { mgr.get_ActiveProfile(dev_var, &mut dev_prof) };
        if hr.is_err() || dev_prof.is_none() {
            // Reset manager on RPC failure so next tick reconnects cleanly
            if hr.0 as u32 == 0x8007_06BA {
                self.manager = None;
            }
            return Err(format!("get_ActiveProfile failed: 0x{:08X}", hr.0 as u32));
        }
        read_device_profile(&dev_prof.unwrap())
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn read_named_profile(
        &mut self,
        profile_id: &str,
        product_id: &str,
    ) -> Result<ComProfileSnapshot, String> {
        self.reconnect();
        let Some(mgr) = &self.manager else {
            return Err("3DxProfileServer COM unavailable".to_string());
        };

        let mut appcfg: Option<IAppcfg> = None;
        let hr = unsafe { mgr.get_Appcfg(BSTR::from(profile_id), &mut appcfg) };
        if hr.is_err() || appcfg.is_none() {
            return Err(format!(
                "get_Appcfg({profile_id}) failed: 0x{:08X}",
                hr.0 as u32
            ));
        }
        let appcfg = appcfg.unwrap();
        let mut dev_prof: Option<IDeviceProfile> = None;
        let hr2 = unsafe {
            appcfg.get_DeviceProfile(VARIANT::from(product_id), BSTR::new(), &mut dev_prof)
        };
        if hr2.is_err() || dev_prof.is_none() {
            return Err(format!("get_DeviceProfile failed: 0x{:08X}", hr2.0 as u32));
        }
        read_device_profile(&dev_prof.unwrap())
    }
}

impl Drop for ProfileComClient {
    fn drop(&mut self) {
        self.manager = None;
        if self.initialized {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn read_device_profile(dp: &IDeviceProfile) -> Result<ComProfileSnapshot, String> {
    let mut id_bstr = BSTR::new();
    let mut title_bstr = BSTR::new();
    let mut hash_code: i32 = 0;

    unsafe {
        let _ = dp.get_Id(&mut id_bstr);
        let _ = dp.get_Title(&mut title_bstr);
        let _ = dp.get_HashCode(&mut hash_code);
    }

    let app_icon = unsafe {
        let mut unk: Option<IUnknown> = None;
        if dp.get_Image(24, &mut unk).is_ok() {
            unk.and_then(|u| decode_unknown_image(&u))
        } else {
            None
        }
    };

    let mut buttons = HashMap::new();
    let mut assignments: Option<IAssignments> = None;
    if unsafe { dp.get_ButtonAssignments(&mut assignments) }.is_ok()
        && let Some(assigns) = assignments
    {
        let mut raw_enum: Option<IUnknown> = None;
        if unsafe { assigns.get_enumerator(&mut raw_enum) }.is_ok()
            && let Some(unk_ev) = raw_enum
            && let Ok(ev) = unk_ev.cast::<IEnumVARIANT>()
        {
            loop {
                let mut item = [VARIANT::default()];
                let mut fetched: u32 = 0;
                let hr = unsafe { ev.Next(&mut item, &mut fetched) };
                if hr.is_err() || fetched == 0 {
                    break;
                }
                if let Some(btn) = variant_to_unknown(&item[0]).and_then(|u| u.cast::<IButton>().ok())
                {
                    let mut vkey_b = BSTR::new();
                    let mut txt_b = BSTR::new();
                    unsafe {
                        let _ = btn.get_V3DK(&mut vkey_b);
                        let _ = btn.get_Text(&mut txt_b);
                    }
                    let vkey = crate::dxcore::bstr_to_string(&vkey_b).trim().to_ascii_uppercase();
                    if !vkey.is_empty() {
                        let icon = unsafe {
                            let mut unk: Option<IUnknown> = None;
                            if btn.get_Image(28, &mut unk).is_ok() {
                                unk.and_then(|u| decode_unknown_image(&u))
                            } else {
                                None
                            }
                        };
                        buttons.insert(
                            vkey,
                            ComButtonData {
                                label: crate::dxcore::bstr_to_string(&txt_b),
                                raw_icon: icon,
                            },
                        );
                    }
                }
            }
        }
    }

    Ok(ComProfileSnapshot {
        id: crate::dxcore::bstr_to_string(&id_bstr),
        title: crate::dxcore::bstr_to_string(&title_bstr),
        hash_code,
        app_icon,
        buttons,
    })
}

fn variant_to_unknown(v: &VARIANT) -> Option<IUnknown> {
    unsafe {
        let vt = v.Anonymous.Anonymous.vt;
        if vt == VT_UNKNOWN || vt == windows::Win32::System::Variant::VT_DISPATCH {
            v.Anonymous.Anonymous.Anonymous.punkVal.as_ref().cloned()
        } else {
            None
        }
    }
}

fn decode_unknown_image(unk: &IUnknown) -> Option<DecodedRgba> {
    let stream: IStream = unk.cast().ok()?;
    let bytes = read_istream_bytes(&stream)?;
    let img = image::load_from_memory_with_format(&bytes, ImageFormat::Png)
        .or_else(|_| image::load_from_memory(&bytes))
        .ok()?;
    let rgba = img.to_rgba8();
    Some(DecodedRgba {
        width: rgba.width(),
        height: rgba.height(),
        data: rgba.into_raw(),
    })
}

fn read_istream_bytes(stream: &IStream) -> Option<Vec<u8>> {
    unsafe {
        let mut stat: STATSTG = zeroed();
        stream.Stat(&mut stat, STATFLAG_NONAME).ok()?;
        let len = stat.cbSize as usize;
        if len == 0 || len > 4 * 1024 * 1024 {
            return None;
        }
        stream.Seek(0, STREAM_SEEK_SET, None).ok()?;
        let mut buf = vec![0u8; len];
        let mut total = 0usize;
        while total < len {
            let mut read = 0u32;
            let chunk = &mut buf[total..];
            let hr = stream.Read(
                chunk.as_mut_ptr() as *mut _,
                chunk.len() as u32,
                Some(&mut read),
            );
            if hr.is_err() || read == 0 {
                break;
            }
            total += read as usize;
        }
        buf.truncate(total);
        if buf.is_empty() { None } else { Some(buf) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn com_reads_active_or_zbrush_profile_when_server_available() {
        let mut client = ProfileComClient::new();
        if !client.is_connected() {
            // Skip gracefully in environments without 3DxWare
            return;
        }
        if let Ok(z) = client.read_named_profile("ID_ZBrush", "c633") {
            assert!(!z.buttons.is_empty());
            assert!(z.buttons.values().any(|b| b.raw_icon.is_some()));
        }
    }
}
