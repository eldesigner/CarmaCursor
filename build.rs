use std::env;
use std::ffi::{c_void, CString};
use std::fs;
use std::path::PathBuf;

use windows::core::PCSTR;
use windows::Win32::Graphics::Direct3D::Fxc::{D3DCompile, D3DCOMPILE_OPTIMIZATION_LEVEL3};
use windows::Win32::Graphics::Direct3D::ID3DBlob;

fn compile_hlsl(src: &str, entry: &str, profile: &str) -> Vec<u8> {
    unsafe {
        let entry_c = CString::new(entry).unwrap();
        let profile_c = CString::new(profile).unwrap();
        let mut code: Option<ID3DBlob> = None;
        let mut errs: Option<ID3DBlob> = None;

        let res = D3DCompile(
            src.as_ptr() as *const c_void,
            src.len(),
            PCSTR::null(),
            None,
            None,
            PCSTR(entry_c.as_ptr() as *const u8),
            PCSTR(profile_c.as_ptr() as *const u8),
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut errs),
        );

        if let Err(e) = res {
            let msg = if let Some(err_blob) = errs {
                let slice = std::slice::from_raw_parts(
                    err_blob.GetBufferPointer() as *const u8,
                    err_blob.GetBufferSize(),
                );
                String::from_utf8_lossy(slice).into_owned()
            } else {
                e.to_string()
            };
            panic!("HLSL build-time compile error in {entry} ({profile}):\n{msg}");
        }

        let blob = code.expect("Missing compiled DXBC blob");
        std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize())
            .to_vec()
    }
}

fn main() {
    println!("cargo:rerun-if-changed=src/shaders.hlsl");
    let src = fs::read_to_string("src/shaders.hlsl").expect("Failed to read src/shaders.hlsl");
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    let targets = [
        ("VS_Splat", "vs_5_0", "vs_splat.dxbc"),
        ("PS_Splat", "ps_5_0", "ps_splat.dxbc"),
        ("VS_Fullscreen", "vs_5_0", "vs_fullscreen.dxbc"),
        ("PS_BloodResolve", "ps_5_0", "ps_blood_resolve.dxbc"),
        ("VS_HandQuad", "vs_5_0", "vs_hand_quad.dxbc"),
        ("PS_Hand3D", "ps_5_0", "ps_hand_3d.dxbc"),
    ];

    for (entry, profile, filename) in targets {
        let dxbc = compile_hlsl(&src, entry, profile);
        fs::write(out_dir.join(filename), dxbc).expect("Failed to write DXBC shader blob");
    }
}
