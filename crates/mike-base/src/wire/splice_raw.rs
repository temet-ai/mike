use crate::wire::manifest::ByteRange;

const MAX_DEPTH: usize = 256;

pub(super) enum RawNode {
    Object {
        span: ByteRange,
        members: Vec<RawMember>,
    },
    Array {
        span: ByteRange,
        items: Vec<RawNode>,
    },
    Scalar {
        span: ByteRange,
    },
}

pub(super) struct RawMember {
    pub key: String,
    pub span: ByteRange,
    pub value: RawNode,
}

impl RawNode {
    pub fn span(&self) -> ByteRange {
        match self {
            RawNode::Object { span, .. } | RawNode::Array { span, .. } | RawNode::Scalar { span } => {
                *span
            }
        }
    }
}

pub(super) fn parse(raw: &[u8]) -> Option<RawNode> {
    let mut parser = Parser {
        raw,
        pos: 0,
        depth: 0,
    };
    parser.skip_ws();
    let node = parser.value()?;
    parser.skip_ws();
    (parser.pos == raw.len()).then_some(node)
}

struct Parser<'a> {
    raw: &'a [u8],
    pos: usize,
    depth: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.raw.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\n' | b'\r' | b'\t')) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, byte: u8) -> Option<()> {
        self.skip_ws();
        (self.peek()? == byte).then(|| self.pos += 1)
    }

    fn value(&mut self) -> Option<RawNode> {
        match self.peek()? {
            b'{' => self.object(),
            b'[' => self.array(),
            b'"' => {
                let start = self.pos;
                self.string()?;
                Some(RawNode::Scalar {
                    span: ByteRange {
                        start,
                        end: self.pos,
                    },
                })
            }
            _ => self.literal(),
        }
    }

    fn string(&mut self) -> Option<()> {
        self.pos += 1;
        loop {
            match self.peek()? {
                b'"' => {
                    self.pos += 1;
                    return Some(());
                }
                b'\\' => self.pos += 2,
                _ => self.pos += 1,
            }
        }
    }

    fn literal(&mut self) -> Option<RawNode> {
        let start = self.pos;
        while let Some(byte) = self.peek() {
            if matches!(byte, b',' | b']' | b'}' | b' ' | b'\n' | b'\r' | b'\t') {
                break;
            }
            self.pos += 1;
        }
        (self.pos > start).then_some(RawNode::Scalar {
            span: ByteRange {
                start,
                end: self.pos,
            },
        })
    }

    fn enter(&mut self) -> Option<usize> {
        self.depth += 1;
        let start = self.pos;
        self.pos += 1;
        self.skip_ws();
        (self.depth <= MAX_DEPTH).then_some(start)
    }

    fn close(&mut self, start: usize) -> ByteRange {
        self.depth -= 1;
        ByteRange {
            start,
            end: self.pos,
        }
    }

    fn after_item(&mut self, closing: u8) -> Option<bool> {
        self.skip_ws();
        let byte = self.peek()?;
        self.pos += 1;
        match byte {
            b',' => Some(false),
            b if b == closing => Some(true),
            _ => None,
        }
    }

    fn object(&mut self) -> Option<RawNode> {
        let start = self.enter()?;
        let mut members = Vec::new();
        if self.peek()? == b'}' {
            self.pos += 1;
        } else {
            loop {
                members.push(self.member()?);
                if self.after_item(b'}')? {
                    break;
                }
            }
        }
        Some(RawNode::Object {
            span: self.close(start),
            members,
        })
    }

    fn member(&mut self) -> Option<RawMember> {
        self.skip_ws();
        if self.peek()? != b'"' {
            return None;
        }
        let key_start = self.pos;
        self.string()?;
        let key: String = serde_json::from_slice(self.raw.get(key_start..self.pos)?).ok()?;
        self.expect(b':')?;
        self.skip_ws();
        let value = self.value()?;
        Some(RawMember {
            key,
            span: ByteRange {
                start: key_start,
                end: value.span().end,
            },
            value,
        })
    }

    fn array(&mut self) -> Option<RawNode> {
        let start = self.enter()?;
        let mut items = Vec::new();
        if self.peek()? == b']' {
            self.pos += 1;
        } else {
            loop {
                self.skip_ws();
                items.push(self.value()?);
                if self.after_item(b']')? {
                    break;
                }
            }
        }
        Some(RawNode::Array {
            span: self.close(start),
            items,
        })
    }
}
