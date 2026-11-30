//! Replay the committed golden fixture (rust/fixtures/sc1233/vectors.json)
//! against the Rust implementation, plus real-asset CRC cross-checks. The
//! fixture itself is regenerated from the C implementation and
//! byte-compared by scripts/test-sc1233.sh, so these values track the
//! reference exactly.

use std::path::Path;

use sc1233::assets::Assets;
use sc1233::crc::{crc16_ccitt_false, window_crc};
use sc1233::pack::{pack_bulk, pack_read, pack_write, FIFO_FRAME_ADDR};
use sc1233::parse::{
    parse_distance_frame, DEFAULT_PEAK_MIN, DIST_CLAMP, FIFO_FRAME_LEN, PEAK_OFFSET,
    SLOT_BYTE_OFFSETS,
};
use sc1233::recipe::host_recipe;

fn fixture() -> serde_json::Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../fixtures/sc1233/vectors.json");
    let text = std::fs::read_to_string(&path).expect("vectors.json");
    serde_json::from_str(&text).expect("vectors.json parses")
}

fn hex_bytes(value: &serde_json::Value) -> Vec<u8> {
    value
        .as_array()
        .expect("byte array")
        .iter()
        .map(|v| {
            let s = v.as_str().expect("hex string");
            let s = s.strip_prefix("0x").expect("0x prefix");
            u8::from_str_radix(s, 16).expect("hex byte")
        })
        .collect()
}

fn hex_u32(value: &serde_json::Value) -> u32 {
    let s = value.as_str().expect("hex string");
    u32::from_str_radix(s.strip_prefix("0x").expect("0x prefix"), 16).expect("hex value")
}

fn make_frame(dists: &[u16; 5], peaks: &[u32; 5]) -> [u8; FIFO_FRAME_LEN] {
    let mut blob = [0u8; FIFO_FRAME_LEN];
    for (slot, &off) in SLOT_BYTE_OFFSETS.iter().enumerate() {
        blob[off] = (dists[slot] & 0xFF) as u8;
        blob[off + 1] = (dists[slot] >> 8) as u8;
    }
    for (i, &p) in peaks.iter().enumerate() {
        let off = PEAK_OFFSET + 4 * i;
        blob[off..off + 4].copy_from_slice(&p.to_le_bytes());
    }
    blob
}

#[test]
fn fixture_recipe() {
    let fx = fixture();
    for entry in fx["recipe"].as_array().expect("recipe array") {
        let host = entry["host"].as_str().expect("host");
        let order = entry["order"].as_str().expect("order");
        let ab_ms = entry["ab_ms"].as_f64().expect("ab_ms");
        let r = host_recipe(host);
        assert_eq!(r.order, order, "recipe order for {host:?}");
        assert_eq!(r.ab_ms, ab_ms, "recipe ab_ms for {host:?}");
    }
}

#[test]
fn fixture_pack() {
    let fx = fixture();
    let w = &fx["pack_write"];
    assert_eq!(
        pack_write(hex_u32(&w["reg"]), hex_u32(&w["value"])),
        hex_bytes(&w["bytes"])[..]
    );
    for entry in fx["pack_read"].as_array().expect("pack_read array") {
        assert_eq!(
            pack_read(hex_u32(&entry["reg"])),
            hex_bytes(&entry["bytes"])[..]
        );
    }
    let b = &fx["pack_bulk"];
    assert_eq!(
        pack_bulk(hex_u32(&b["reg"]), &hex_bytes(&b["payload"])),
        hex_bytes(&b["bytes"])
    );
}

#[test]
fn fixture_crc() {
    let fx = fixture();
    let crc = &fx["crc"];
    let check = &crc["ccitt_false_check"];
    let input = check["input"].as_str().expect("input");
    let init = u16::try_from(hex_u32(&check["init"])).expect("init u16");
    let expected = u16::try_from(hex_u32(&check["expected"])).expect("expected u16");
    assert_eq!(crc16_ccitt_false(input.as_bytes(), init), expected);

    // window_crc composes addr (BE u16) with the payload.
    let window = &crc["window"];
    let addr = u16::try_from(hex_u32(&window["addr"])).expect("addr u16");
    let data = hex_bytes(&window["data"]);
    let mut joined = vec![(addr >> 8) as u8, (addr & 0xFF) as u8];
    joined.extend_from_slice(&data);
    assert_eq!(window_crc(addr, &data), crc16_ccitt_false(&joined, 0xFFFF));
}

#[test]
fn fixture_parse_constants() {
    let fx = fixture();
    let p = &fx["parse"];
    assert_eq!(p["frame_len"].as_u64(), Some(FIFO_FRAME_LEN as u64));
    assert_eq!(p["peak_offset"].as_u64(), Some(PEAK_OFFSET as u64));
    let offsets: Vec<usize> = p["slot_byte_offsets"]
        .as_array()
        .expect("offsets")
        .iter()
        .map(|v| v.as_u64().expect("offset") as usize)
        .collect();
    assert_eq!(offsets, SLOT_BYTE_OFFSETS);
    assert_eq!(
        p["default_peak_min"].as_u64(),
        Some(u64::from(DEFAULT_PEAK_MIN))
    );
    assert_eq!(
        hex_u32(&fx["parse"]["cases"][0]["expected"]["distance"]),
        0x0100
    );
    // DIST_CLAMP cross-check from the far_slot_invalid case: 0x2000 clamps.
    assert!(u16::try_from(hex_u32(&p["cases"][4]["dists"][0])).unwrap() > DIST_CLAMP);
    assert_eq!(p["assets"]["table_len"].as_u64(), Some(54));
}

#[test]
fn fixture_parse_cases() {
    let fx = fixture();
    let p = &fx["parse"];
    let mut base_dists = [0u16; 5];
    for (i, v) in p["dists"].as_array().expect("dists").iter().enumerate() {
        base_dists[i] = u16::try_from(hex_u32(v)).expect("dist");
    }
    let default_peaks = [0u32; 5];

    for case in p["cases"].as_array().expect("cases") {
        let name = case["name"].as_str().expect("case name");
        let mut dists = base_dists;
        if let Some(over) = case.get("dists") {
            for (i, v) in over.as_array().expect("dist override").iter().enumerate() {
                dists[i] = u16::try_from(hex_u32(v)).expect("dist");
            }
        }
        let mut peaks = default_peaks;
        if let Some(list) = case.get("peaks") {
            for (i, v) in list.as_array().expect("peaks").iter().enumerate() {
                peaks[i] = v.as_u64().expect("peak") as u32;
            }
        }
        let frame = parse_distance_frame(&make_frame(&dists, &peaks), DEFAULT_PEAK_MIN);
        let expected = &case["expected"];
        assert_eq!(
            i64::from(frame.person),
            expected["person"].as_i64().expect("person"),
            "person for case {name}"
        );
        if let Some(v) = expected.get("valid_slots") {
            assert_eq!(
                i64::from(frame.valid_slots),
                v.as_i64().expect("valid_slots"),
                "{name}"
            );
        }
        if let Some(v) = expected.get("distance") {
            let want = if v.is_string() {
                hex_u32(v)
            } else {
                v.as_u64().expect("distance") as u32
            };
            assert_eq!(u32::from(frame.distance), want, "distance for {name}");
        }
        if let Some(v) = expected.get("peak") {
            assert_eq!(
                u64::from(frame.peak),
                v.as_u64().expect("peak"),
                "peak for {name}"
            );
        }
        if let Some(v) = expected.get("best_slot") {
            assert_eq!(
                i64::from(frame.best_slot),
                v.as_i64().expect("best_slot"),
                "{name}"
            );
        }
    }
}

#[test]
fn fixture_assets_crcs() {
    let fx = fixture();
    let assets_spec = &fx["parse"]["assets"];
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../dten_re/assets");
    let assets = Assets::load(&dir).expect("assets load");
    assert_eq!(
        assets.addrs.len(),
        assets_spec["table_len"].as_u64().unwrap() as usize
    );
    assert_eq!(
        u32::from(assets.crc_20000),
        hex_u32(&assets_spec["crc_20000"])
    );
    assert_eq!(
        u32::from(assets.crc_30000),
        hex_u32(&assets_spec["crc_30000"])
    );
    assert_eq!(pack_read(FIFO_FRAME_ADDR)[0], 0x0B);
}
