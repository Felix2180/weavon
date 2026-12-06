// Entity mappings from the W3C combined XML entity set.
// https://www.w3.org/2003/entities/2007/w3centities-f.ent
// Copyright 1998–2011 W3C. Distributed under the second grant in that file,
// which permits use, reproduction, and creation of derivative works.

// The shared HTML entity table resolves the names common to both sets.
pub(crate) fn docbook_entity(name: &str) -> Option<&'static str> {
    for line in weavon_data::cold::get(weavon_data::cold::XMLFORMATS_ENTITIES).lines() {
        if let Some((key, value)) = line.split_once('\t')
            && key == name
        {
            return Some(value);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities_table_matches_pre_pack_fingerprint() {
        let pairs: Vec<(&str, &str)> =
            weavon_data::cold::get(weavon_data::cold::XMLFORMATS_ENTITIES)
                .lines()
                .map(|line| line.split_once('\t').expect("pair"))
                .collect();
        assert!(pairs.windows(2).all(|w| w[0].0 < w[1].0));
        let mut fp: u64 = 0xcbf2_9ce4_8422_2325;
        for (ks, vs) in pairs {
            assert_eq!(docbook_entity(ks), Some(vs));
            for byte in ks.bytes().chain([0xFF]).chain(vs.bytes()).chain([0xFF]) {
                fp = (fp ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
            }
        }
        assert_eq!(fp, 0x5e12_a6f0_b655_e7d4);
        assert_eq!(docbook_entity(""), None);
        assert_eq!(docbook_entity("unknown"), None);
    }
}
