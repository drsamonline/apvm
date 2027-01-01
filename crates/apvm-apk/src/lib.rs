pub mod arsc;
pub mod axml;
pub mod compat;

pub use arsc::{parse_arsc, ResValue, ResourceEntry, ResourceTable, ResourceVariant};
pub use axml::{parse_axml, AttrValue, AxmlError, XmlAttr, XmlElement};
pub use compat::{inspect_apk, ApkReport, CompatTier, DexInfo, ManifestInfo, NativeInfo};

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};
    use zip::write::SimpleFileOptions;
    use zip::ZipWriter;

    fn push_u16(buf: &mut Vec<u8>, v: u16) {
        buf.extend_from_slice(&v.to_le_bytes());
    }

    fn push_u32(buf: &mut Vec<u8>, v: u32) {
        buf.extend_from_slice(&v.to_le_bytes());
    }

    /// Builds a minimal valid UTF-8 AXML buffer with a manifest + activity + launcher intent.
    fn build_synthetic_axml(pkg: &str, version_name: &str, min_sdk: u32) -> Vec<u8> {
        let strings = vec![
            "manifest",
            "package",
            pkg,
            "versionName",
            version_name,
            "versionCode",
            "uses-sdk",
            "minSdkVersion",
            "targetSdkVersion",
            "uses-permission",
            "name",
            "android.permission.INTERNET",
            "application",
            "activity",
            "com.example.MainActivity",
            "intent-filter",
            "action",
            "android.intent.action.MAIN",
            "category",
            "android.intent.category.LAUNCHER",
        ];

        // String pool (UTF-8)
        let mut sdata = Vec::new();
        let mut offsets = Vec::new();
        for s in &strings {
            offsets.push(sdata.len() as u32);
            sdata.push(s.chars().count() as u8);
            sdata.push(s.len() as u8);
            sdata.extend_from_slice(s.as_bytes());
            sdata.push(0);
        }
        while sdata.len() % 4 != 0 {
            sdata.push(0);
        }
        let header_size: u16 = 28;
        let strings_start = header_size as u32 + (strings.len() as u32) * 4;
        let pool_size = strings_start + sdata.len() as u32;

        let mut pool = Vec::new();
        push_u16(&mut pool, 0x0001); // RES_STRING_POOL_TYPE
        push_u16(&mut pool, header_size);
        push_u32(&mut pool, pool_size);
        push_u32(&mut pool, strings.len() as u32);
        push_u32(&mut pool, 0); // styleCount
        push_u32(&mut pool, 1 << 8); // UTF8_FLAG
        push_u32(&mut pool, strings_start);
        push_u32(&mut pool, 0); // stylesStart
        for off in offsets {
            push_u32(&mut pool, off);
        }
        pool.extend_from_slice(&sdata);

        let mut body = Vec::new();
        body.extend_from_slice(&pool);

        let start_elem = |buf: &mut Vec<u8>, name_idx: u32, attrs: &[(u32, u8, u32)]| {
            let chunk_size = 36u32 + (attrs.len() as u32) * 20;
            push_u16(buf, 0x0102);
            push_u16(buf, 16);
            push_u32(buf, chunk_size);
            push_u32(buf, 1); // line
            push_u32(buf, u32::MAX); // comment
            push_u32(buf, u32::MAX); // ns
            push_u32(buf, name_idx);
            push_u16(buf, 20); // attrStart
            push_u16(buf, 20); // attrSize
            push_u16(buf, attrs.len() as u16);
            push_u16(buf, 0);
            push_u16(buf, 0);
            push_u16(buf, 0);
            for &(aname, typ, val) in attrs {
                push_u32(buf, u32::MAX); // ns
                push_u32(buf, aname);
                push_u32(buf, if typ == 0x03 { val } else { u32::MAX });
                push_u16(buf, 8);
                buf.push(0);
                buf.push(typ);
                push_u32(buf, val);
            }
        };
        let end_elem = |buf: &mut Vec<u8>, name_idx: u32| {
            push_u16(buf, 0x0103);
            push_u16(buf, 16);
            push_u32(buf, 24);
            push_u32(buf, 1);
            push_u32(buf, u32::MAX);
            push_u32(buf, u32::MAX);
            push_u32(buf, name_idx);
        };

        // <manifest package="..." versionName="..." versionCode="7">
        start_elem(&mut body, 0, &[(1, 0x03, 2), (3, 0x03, 4), (5, 0x10, 7)]);
        start_elem(&mut body, 6, &[(7, 0x10, min_sdk), (8, 0x10, 34)]);
        end_elem(&mut body, 6);
        start_elem(&mut body, 9, &[(10, 0x03, 11)]);
        end_elem(&mut body, 9);
        start_elem(&mut body, 12, &[]);
        start_elem(&mut body, 13, &[(10, 0x03, 14)]);
        start_elem(&mut body, 15, &[]);
        start_elem(&mut body, 16, &[(10, 0x03, 17)]);
        end_elem(&mut body, 16);
        start_elem(&mut body, 18, &[(10, 0x03, 19)]);
        end_elem(&mut body, 18);
        end_elem(&mut body, 15);
        end_elem(&mut body, 13);
        end_elem(&mut body, 12);
        end_elem(&mut body, 0);

        let mut out = Vec::new();
        push_u16(&mut out, 0x0003);
        push_u16(&mut out, 8);
        push_u32(&mut out, 8 + body.len() as u32);
        out.extend_from_slice(&body);
        out
    }

    fn write_test_apk(path: &std::path::Path, extra_entries: &[(&str, &[u8])]) {
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut z = ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default();
            z.start_file("AndroidManifest.xml", opts).unwrap();
            z.write_all(&build_synthetic_axml("com.example.hello", "1.2.3", 24))
                .unwrap();
            z.start_file("classes.dex", opts).unwrap();
            z.write_all(&[0u8; 128]).unwrap();
            for (k, v) in extra_entries {
                z.start_file(*k, opts).unwrap();
                z.write_all(v).unwrap();
            }
            z.finish().unwrap();
        }
        std::fs::write(path, cursor.into_inner()).unwrap();
    }

    #[test]
    fn inspects_tier_a_xml_apk() {
        let p = std::env::temp_dir().join("apvm_test_tier_a.apk");
        write_test_apk(&p, &[("res/layout/activity_main.xml", b"<xml/>")]);
        let r = inspect_apk(&p).unwrap();
        let _ = std::fs::remove_file(&p);

        assert_eq!(r.manifest.package, "com.example.hello");
        assert_eq!(r.manifest.version_name.as_deref(), Some("1.2.3"));
        assert_eq!(r.manifest.version_code, Some(7));
        assert_eq!(r.manifest.min_sdk, Some(24));
        assert_eq!(
            r.manifest.launcher_activity.as_deref(),
            Some("com.example.MainActivity")
        );
        assert_eq!(r.tier, CompatTier::A);
    }

    #[test]
    fn inspects_tier_b_webview_apk() {
        let p = std::env::temp_dir().join("apvm_test_tier_b.apk");
        write_test_apk(&p, &[("assets/www/index.html", b"<h1>Hi</h1>")]);
        let r = inspect_apk(&p).unwrap();
        let _ = std::fs::remove_file(&p);

        assert_eq!(r.tier, CompatTier::B);
        assert!(r
            .detected_engines
            .iter()
            .any(|e| e.contains("WebView")));
    }

    #[test]
    fn inspects_tier_d_arm_unity_apk() {
        let p = std::env::temp_dir().join("apvm_test_tier_d.apk");
        write_test_apk(&p, &[("lib/arm64-v8a/libunity.so", b"\x7fELF")]);
        let r = inspect_apk(&p).unwrap();
        let _ = std::fs::remove_file(&p);

        assert_eq!(r.tier, CompatTier::D);
        assert!(r.native.abis.contains(&"arm64-v8a".to_string()));
    }

    #[test]
    fn inspects_xapk_split_bundle() {
        let base_apk = std::env::temp_dir().join("apvm_test_xapk_base.apk");
        write_test_apk(&base_apk, &[("res/layout/activity_main.xml", b"<xml/>")]);
        let base_bytes = std::fs::read(&base_apk).unwrap();
        let _ = std::fs::remove_file(&base_apk);

        let xapk_path = std::env::temp_dir().join("apvm_test_bundle.xapk");
        let mut cursor = Cursor::new(Vec::new());
        {
            let mut z = ZipWriter::new(&mut cursor);
            let opts = SimpleFileOptions::default();
            z.start_file("base.apk", opts).unwrap();
            z.write_all(&base_bytes).unwrap();
            z.start_file("config.arm64_v8a.apk", opts).unwrap();
            z.write_all(b"dummy-split").unwrap();
            z.start_file("Android/obb/com.example.hello/main.1.obb", opts)
                .unwrap();
            z.write_all(b"dummy-obb").unwrap();
            z.finish().unwrap();
        }
        std::fs::write(&xapk_path, cursor.into_inner()).unwrap();

        let r = inspect_apk(&xapk_path).unwrap();
        let _ = std::fs::remove_file(&xapk_path);

        assert_eq!(r.bundle_format, "XAPK");
        assert_eq!(r.split_apk_count, 2);
        assert_eq!(r.obb_count, 1);
        assert_eq!(r.manifest.package, "com.example.hello");
        assert!(r.native.abis.contains(&"arm64-v8a".to_string()));
    }

    #[test]
    fn handles_corrupt_and_truncated_inputs_without_panicking() {
        for len in [0usize, 1, 4, 8, 16, 64] {
            let buf = vec![0xFFu8; len];
            assert!(parse_axml(&buf).is_err());
            assert!(parse_arsc(&buf).is_err());
        }
        let mut bad_hdr = vec![0u8; 32];
        bad_hdr[0..2].copy_from_slice(&0x0003u16.to_le_bytes());
        assert!(parse_axml(&bad_hdr).is_err());
    }
}
