//! Decoder for Dorico's binary `score.dtn` tree.
//!
//! The format is undocumented; this layout was inferred, for interoperability,
//! from projects saved by Dorico 4 and 6 and is validated strictly so that an
//! unfamiliar revision fails loudly instead of producing a misleading score.
//!
//! Layout: two little-endian `u32` format words (`4`, `1`), a counted table of
//! NUL-terminated key strings, a counted table of NUL-terminated value
//! strings, then a counted list of nodes in id order with node 0 as the root.
//! Each node is a tag byte, whose low two bits give its kind, followed by
//! LEB128 integers: scalars and empty arrays hold `key, value`; objects and
//! arrays hold `key, type, count` and then `count` child ids.

use crate::DoricoError;

const FORMAT_WORDS: (u32, u32) = (4, 1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Scalar,
    EmptyArray,
    Object,
    Array,
}

struct RawNode {
    kind: Kind,
    key: u32,
    value: u32,
    first: u32,
    count: u32,
}

pub(crate) struct Tree {
    keys: Vec<String>,
    values: Vec<String>,
    nodes: Vec<RawNode>,
    children: Vec<u32>,
}

fn tree_error(offset: usize, message: impl Into<String>) -> DoricoError {
    DoricoError::Tree {
        offset,
        message: message.into(),
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    fn u32(&mut self) -> Result<u32, DoricoError> {
        let field = self
            .bytes
            .get(self.offset..self.offset + 4)
            .ok_or_else(|| tree_error(self.offset, "truncated header"))?;
        self.offset += 4;
        Ok(u32::from_le_bytes([field[0], field[1], field[2], field[3]]))
    }

    fn byte(&mut self) -> Result<u8, DoricoError> {
        let byte = *self
            .bytes
            .get(self.offset)
            .ok_or_else(|| tree_error(self.offset, "truncated node table"))?;
        self.offset += 1;
        Ok(byte)
    }

    fn varint(&mut self) -> Result<u32, DoricoError> {
        let start = self.offset;
        let mut value: u64 = 0;
        for shift in (0..35).step_by(7) {
            let byte = self.byte()?;
            value |= u64::from(byte & 0x7f) << shift;
            if byte & 0x80 == 0 {
                return u32::try_from(value)
                    .map_err(|_| tree_error(start, "integer does not fit in 32 bits"));
            }
        }
        Err(tree_error(start, "integer is longer than five bytes"))
    }

    fn string(&mut self) -> Result<&'a [u8], DoricoError> {
        let rest = &self.bytes[self.offset..];
        let length = rest
            .iter()
            .position(|&b| b == 0)
            .ok_or_else(|| tree_error(self.offset, "unterminated string"))?;
        self.offset += length + 1;
        Ok(&rest[..length])
    }

    /// Item counts are bounded by the remaining input, so a corrupt count
    /// cannot trigger an oversized allocation.
    fn count(&mut self, minimum_item_bytes: usize, what: &str) -> Result<usize, DoricoError> {
        let start = self.offset;
        let count = self.u32()? as usize;
        if count > (self.bytes.len() - self.offset) / minimum_item_bytes {
            return Err(tree_error(start, format!("{what} count exceeds the input")));
        }
        Ok(count)
    }
}

pub(crate) fn decode(bytes: &[u8]) -> Result<Tree, DoricoError> {
    let mut reader = Reader { bytes, offset: 0 };
    let words = (reader.u32()?, reader.u32()?);
    if words != FORMAT_WORDS {
        return Err(DoricoError::UnsupportedFormat(format!(
            "score.dtn format words {}.{}",
            words.0, words.1
        )));
    }
    let key_count = reader.count(1, "key")?;
    let mut keys = Vec::with_capacity(key_count);
    for _ in 0..key_count {
        let start = reader.offset;
        let key = std::str::from_utf8(reader.string()?)
            .map_err(|_| tree_error(start, "key is not UTF-8"))?;
        keys.push(key.to_owned());
    }
    let value_count = reader.count(1, "value")?;
    let mut values = Vec::with_capacity(value_count);
    for _ in 0..value_count {
        values.push(String::from_utf8_lossy(reader.string()?).into_owned());
    }
    let node_count = reader.count(3, "node")?;
    let mut nodes = Vec::with_capacity(node_count);
    let mut children = Vec::new();
    for index in 0..node_count {
        let start = reader.offset;
        // The upper tag bits differ between files and do not affect structure.
        let kind = match reader.byte()? & 3 {
            0 => Kind::Scalar,
            1 => Kind::EmptyArray,
            2 => Kind::Object,
            _ => Kind::Array,
        };
        let key = reader.varint()?;
        if key as usize >= keys.len() {
            return Err(tree_error(start, "node key is out of range"));
        }
        let node = match kind {
            Kind::Scalar | Kind::EmptyArray => {
                let value = reader.varint()?;
                if value as usize >= values.len() {
                    return Err(tree_error(start, "node value is out of range"));
                }
                RawNode {
                    kind,
                    key,
                    value,
                    first: 0,
                    count: 0,
                }
            }
            Kind::Object | Kind::Array => {
                let _container_type = reader.varint()?;
                let count = reader.varint()?;
                if count as usize > bytes.len() - reader.offset {
                    return Err(tree_error(start, "child count exceeds the input"));
                }
                let first = children.len() as u32;
                for _ in 0..count {
                    let child = reader.varint()?;
                    // Children always follow their parent, which also rules out cycles.
                    if child as usize <= index || child as usize >= node_count {
                        return Err(tree_error(start, "child reference is out of order"));
                    }
                    children.push(child);
                }
                RawNode {
                    kind,
                    key,
                    value: 0,
                    first,
                    count,
                }
            }
        };
        nodes.push(node);
    }
    if reader.offset != bytes.len() {
        return Err(tree_error(
            reader.offset,
            "unexpected data after the node table",
        ));
    }
    if nodes.first().map(|node| node.kind) != Some(Kind::Object) {
        return Err(tree_error(0, "the root node is not an object"));
    }
    Ok(Tree {
        keys,
        values,
        nodes,
        children,
    })
}

impl Tree {
    pub(crate) fn root(&self) -> Node<'_> {
        Node {
            tree: self,
            index: 0,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Node<'t> {
    tree: &'t Tree,
    index: u32,
}

pub(crate) struct Children<'t> {
    tree: &'t Tree,
    ids: std::slice::Iter<'t, u32>,
}

impl<'t> Iterator for Children<'t> {
    type Item = Node<'t>;

    fn next(&mut self) -> Option<Node<'t>> {
        self.ids.next().map(|&index| Node {
            tree: self.tree,
            index,
        })
    }
}

impl<'t> Node<'t> {
    fn raw(self) -> &'t RawNode {
        &self.tree.nodes[self.index as usize]
    }

    pub(crate) fn key(self) -> &'t str {
        &self.tree.keys[self.raw().key as usize]
    }

    /// The value of a scalar node.
    pub(crate) fn text(self) -> Option<&'t str> {
        let raw = self.raw();
        (raw.kind == Kind::Scalar).then(|| self.tree.values[raw.value as usize].as_str())
    }

    pub(crate) fn children(self) -> Children<'t> {
        let raw = self.raw();
        let start = raw.first as usize;
        Children {
            tree: self.tree,
            ids: self.tree.children[start..start + raw.count as usize].iter(),
        }
    }

    pub(crate) fn child(self, key: &str) -> Option<Node<'t>> {
        self.children().find(|child| child.key() == key)
    }

    /// Follow a `/`-separated path of object keys.
    pub(crate) fn get(self, path: &str) -> Option<Node<'t>> {
        path.split('/').try_fold(self, |node, key| node.child(key))
    }

    pub(crate) fn str(self, path: &str) -> Option<&'t str> {
        self.get(path).and_then(Node::text)
    }

    /// Elements of a list, which Dorico stores either directly as an array or
    /// as an object wrapping an `array` child. Each element's key names its type.
    pub(crate) fn items(self) -> Children<'t> {
        match self.raw().kind {
            Kind::Array => self.children(),
            Kind::Object => match self.child("array") {
                Some(array) if array.raw().kind == Kind::Array => array.children(),
                _ => self.tree.empty(),
            },
            Kind::Scalar | Kind::EmptyArray => self.tree.empty(),
        }
    }
}

impl Tree {
    fn empty(&self) -> Children<'_> {
        Children {
            tree: self,
            ids: [].iter(),
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Encodes a tree for tests: scalars are `(key, Some(value))`, containers
    /// are `(key, None)` with children listed in `edges`.
    pub(crate) struct Builder {
        keys: Vec<String>,
        values: Vec<String>,
        nodes: Vec<(u8, u32, u32, Vec<u32>)>,
    }

    impl Builder {
        pub(crate) fn new() -> Self {
            Self {
                keys: Vec::new(),
                values: vec![String::new()],
                nodes: Vec::new(),
            }
        }

        fn intern(table: &mut Vec<String>, text: &str) -> u32 {
            match table.iter().position(|item| item == text) {
                Some(index) => index as u32,
                None => {
                    table.push(text.to_owned());
                    (table.len() - 1) as u32
                }
            }
        }

        /// Reserve a node so that children can be added after their parent.
        pub(crate) fn object(&mut self, key: &str) -> u32 {
            self.container(key, 2)
        }

        pub(crate) fn array(&mut self, key: &str) -> u32 {
            self.container(key, 3)
        }

        fn container(&mut self, key: &str, kind: u8) -> u32 {
            let key = Self::intern(&mut self.keys, key);
            self.nodes.push((kind, key, 0, Vec::new()));
            (self.nodes.len() - 1) as u32
        }

        pub(crate) fn scalar(&mut self, parent: u32, key: &str, value: &str) -> u32 {
            let key = Self::intern(&mut self.keys, key);
            let value = Self::intern(&mut self.values, value);
            self.nodes.push((0, key, value, Vec::new()));
            let id = (self.nodes.len() - 1) as u32;
            self.nodes[parent as usize].3.push(id);
            id
        }

        pub(crate) fn nest(&mut self, parent: u32, key: &str, kind_is_array: bool) -> u32 {
            let id = if kind_is_array {
                self.array(key)
            } else {
                self.object(key)
            };
            self.nodes[parent as usize].3.push(id);
            id
        }

        pub(crate) fn encode(&self) -> Vec<u8> {
            fn varint(out: &mut Vec<u8>, mut value: u32) {
                loop {
                    let byte = (value & 0x7f) as u8;
                    value >>= 7;
                    if value == 0 {
                        out.push(byte);
                        return;
                    }
                    out.push(byte | 0x80);
                }
            }
            let mut out = Vec::new();
            out.extend(4_u32.to_le_bytes());
            out.extend(1_u32.to_le_bytes());
            for table in [&self.keys, &self.values] {
                out.extend((table.len() as u32).to_le_bytes());
                for item in table {
                    out.extend(item.as_bytes());
                    out.push(0);
                }
            }
            out.extend((self.nodes.len() as u32).to_le_bytes());
            for (kind, key, value, children) in &self.nodes {
                out.push(0x80 | kind);
                varint(&mut out, *key);
                if *kind < 2 {
                    varint(&mut out, *value);
                } else {
                    varint(&mut out, 0);
                    varint(&mut out, children.len() as u32);
                    for &child in children {
                        varint(&mut out, child);
                    }
                }
            }
            out
        }
    }

    #[test]
    fn decodes_nested_objects_arrays_and_wrapped_lists() {
        let mut b = Builder::new();
        let root = b.object("kScore");
        let players = b.nest(root, "scorePlayers", false);
        let array = b.nest(players, "array", true);
        let player = b.nest(array, "scorePlayer", false);
        b.scalar(player, "playerID", "7");
        b.scalar(root, "fileVersion", "1.1417");
        let tree = decode(&b.encode()).unwrap();
        let root = tree.root();
        assert_eq!(root.str("fileVersion"), Some("1.1417"));
        let ids: Vec<_> = root
            .child("scorePlayers")
            .unwrap()
            .items()
            .map(|item| (item.key(), item.str("playerID")))
            .collect();
        assert_eq!(ids, [("scorePlayer", Some("7"))]);
    }

    #[test]
    fn rejects_trailing_bytes_and_backward_references() {
        let mut b = Builder::new();
        let root = b.object("kScore");
        b.scalar(root, "a", "1");
        let mut bytes = b.encode();
        bytes.push(0);
        assert!(matches!(decode(&bytes), Err(DoricoError::Tree { .. })));

        let mut b = Builder::new();
        let root = b.object("kScore");
        b.nodes[root as usize].3.push(0);
        assert!(matches!(decode(&b.encode()), Err(DoricoError::Tree { .. })));
    }

    #[test]
    fn rejects_unknown_format_words() {
        let mut bytes = Builder::new().encode();
        bytes[0] = 5;
        assert!(matches!(
            decode(&bytes),
            Err(DoricoError::UnsupportedFormat(_))
        ));
    }
}
