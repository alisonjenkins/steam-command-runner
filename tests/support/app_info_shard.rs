//! Writes a shard of Steam's app metadata cache, as `src/steam/app_info.rs`
//! describes it.

pub enum Node {
    Map(Vec<(&'static str, Node)>),
    Text(&'static str),
    Number(i32),
}

const HASH: [u8; 20] = [0xAB; 20];

fn write_map(entries: &[(&'static str, Node)], keys: &mut Vec<&'static str>, out: &mut Vec<u8>) {
    for (key, node) in entries {
        out.push(match node {
            Node::Map(_) => 0,
            Node::Text(_) => 1,
            Node::Number(_) => 2,
        });
        let index = keys.iter().position(|k| k == key).unwrap_or_else(|| {
            keys.push(key);
            keys.len() - 1
        });
        out.extend((index as u32).to_le_bytes());
        match node {
            Node::Map(children) => write_map(children, keys, out),
            Node::Text(text) => {
                out.extend(text.as_bytes());
                out.push(0);
            }
            Node::Number(number) => out.extend(number.to_le_bytes()),
        }
    }
    out.push(8);
}

pub fn shard(apps: Vec<(u32, Node)>) -> Vec<u8> {
    let count = apps.len() as u32;
    let mut keys = Vec::new();
    let mut index = Vec::new();
    let mut data = Vec::new();
    for (id, info) in apps {
        let mut record = HASH.to_vec();
        write_map(&[("appinfo", info)], &mut keys, &mut record);
        index.extend(id.to_le_bytes());
        index.extend((data.len() as u32).to_le_bytes());
        index.extend((record.len() as u32).to_le_bytes());
        index.extend([0; 68]);
        data.extend(record);
    }
    let strings: Vec<u8> = keys
        .iter()
        .flat_map(|key| key.bytes().chain(std::iter::once(0)))
        .collect();

    let header = [
        0x0756_442A,
        1,
        0,
        256,
        count,
        index.len() as u32,
        keys.len() as u32,
        strings.len() as u32,
        data.len() as u32,
        0,
        0,
    ];
    let mut out: Vec<u8> = header.iter().flat_map(|n| n.to_le_bytes()).collect();
    out.extend(index);
    out.extend(strings);
    out.extend(data);
    out
}
