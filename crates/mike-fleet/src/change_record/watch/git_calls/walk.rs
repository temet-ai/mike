use std::path::Path;

use super::parts::Part;
use super::{Dir, normal, resolve};

const LEADING_KEYWORDS: &[&str] = &["do", "then", "!"];
const BLOCK_STARTS: &[&str] = &["if", "while", "until", "for", "select", "case"];
const BLOCK_ENDS: &[&str] = &["fi", "done", "esac"];

impl Dir {
    fn path(&self) -> Option<&str> {
        match self {
            Self::Said(path) | Self::Assumed(path) => Some(path),
            Self::Unknown => None,
        }
    }

    fn or_unknown_unless_same(self, other: &Self) -> Self {
        if self == *other {
            return self;
        }
        match self.path() {
            Some(path) if other.path() == Some(path) => Self::Assumed(path.to_owned()),
            _ => Self::Unknown,
        }
    }
}

#[derive(Clone)]
pub struct Folders {
    pub here: Dir,
    before: Dir,
    pushed: Vec<Dir>,
}

impl Folders {
    pub fn starting_in(cwd: Option<&str>) -> Self {
        let here = cwd
            .filter(|cwd| cwd.starts_with('/'))
            .map_or(Dir::Unknown, |cwd| Dir::Assumed(normal(Path::new(cwd))));
        Self {
            here,
            before: Dir::Unknown,
            pushed: Vec::new(),
        }
    }

    fn go(&mut self, to: Dir) {
        self.before = std::mem::replace(&mut self.here, to);
    }

    pub fn follow(&mut self, program: &str, args: &[String]) -> bool {
        match program {
            "cd" => self.go(self.entered(args)),
            "pushd" => {
                self.pushed.push(self.here.clone());
                self.go(self.entered(args));
            }
            "popd" => {
                let back = self.pushed.pop().unwrap_or(Dir::Unknown);
                self.go(back);
            }
            _ => return false,
        }
        true
    }

    fn entered(&self, args: &[String]) -> Dir {
        match args
            .iter()
            .find(|arg| *arg == "-" || !arg.starts_with('-'))
            .map(String::as_str)
        {
            Some("-") => self.before.clone(),
            Some(folder) => resolve(&self.here, folder),
            None => Dir::Unknown,
        }
    }

    fn agreed(self, other: &Self) -> Self {
        let pushed = if self.pushed == other.pushed {
            self.pushed
        } else {
            Vec::new()
        };
        Self {
            here: self.here.or_unknown_unless_same(&other.here),
            before: self.before.or_unknown_unless_same(&other.before),
            pushed,
        }
    }
}

struct Block {
    start: Folders,
    ends: Vec<Folders>,
    is_case: bool,
    has_else: bool,
}

enum Frame {
    Parentheses(Folders),
    Braces { of_function: Option<Folders> },
    Block(Block),
}

pub struct Shell {
    pub folders: Folders,
    frames: Vec<Frame>,
    in_pattern: bool,
    just_opened: bool,
    function_named: bool,
}

impl Shell {
    pub fn starting_in(cwd: Option<&str>) -> Self {
        Self {
            folders: Folders::starting_in(cwd),
            frames: Vec::new(),
            in_pattern: false,
            just_opened: false,
            function_named: false,
        }
    }

    pub fn command<'a>(&mut self, part: &'a Part) -> &'a [String] {
        let just_opened = std::mem::take(&mut self.just_opened);
        match part {
            Part::Command(words) => return self.past_keywords(words),
            Part::Open => self.open(),
            Part::Close => self.close(just_opened),
            Part::NextArm => self.next_arm(),
        }
        &[]
    }

    fn open(&mut self) {
        if !self.in_pattern {
            self.frames.push(Frame::Parentheses(self.folders.clone()));
            self.just_opened = true;
        }
    }

    fn close(&mut self, just_opened: bool) {
        if std::mem::take(&mut self.in_pattern) {
            return;
        }
        let opened = self
            .frames
            .iter()
            .rposition(|frame| matches!(frame, Frame::Parentheses(_)));
        if let Some(Frame::Parentheses(outside)) =
            opened.and_then(|at| self.frames.drain(at..).next())
        {
            self.folders = outside;
            self.function_named = just_opened;
        }
    }

    fn next_arm(&mut self) {
        if matches!(self.frames.last(), Some(Frame::Block(block)) if block.is_case) {
            self.end_branch();
            self.in_pattern = true;
        }
    }

    fn past_keywords<'a>(&mut self, words: &'a [String]) -> &'a [String] {
        let function_named = std::mem::take(&mut self.function_named);
        let mut rest = words;
        while let Some((word, tail)) = rest.split_first() {
            let word = word.as_str();
            if self.in_pattern && word != "esac" {
                return &[];
            }
            rest = tail;
            match word {
                "function" => {
                    rest = tail.get(1..).unwrap_or_default();
                    self.function_named = true;
                }
                "{" => self.open_braces(function_named || self.function_named),
                "}" => self.close_braces(),
                "else" | "elif" => self.other_branch(word == "else"),
                word if BLOCK_STARTS.contains(&word) => {
                    self.start_block(word == "case");
                    if matches!(word, "for" | "select" | "case") {
                        return &[];
                    }
                }
                word if BLOCK_ENDS.contains(&word) => self.end_block(),
                word if LEADING_KEYWORDS.contains(&word) => {}
                _ => return words_from(words, rest),
            }
        }
        rest
    }

    fn open_braces(&mut self, of_function: bool) {
        self.function_named = false;
        self.frames.push(Frame::Braces {
            of_function: of_function.then(|| self.folders.clone()),
        });
    }

    fn close_braces(&mut self) {
        if let Some(Frame::Braces { of_function }) = self
            .frames
            .pop_if(|frame| matches!(frame, Frame::Braces { .. }))
            && let Some(outside) = of_function
        {
            self.folders = outside;
        }
    }

    fn start_block(&mut self, is_case: bool) {
        self.in_pattern = is_case;
        self.frames.push(Frame::Block(Block {
            start: self.folders.clone(),
            ends: Vec::new(),
            is_case,
            has_else: false,
        }));
    }

    fn other_branch(&mut self, is_else: bool) {
        self.end_branch();
        if let Some(Frame::Block(block)) = self.frames.last_mut() {
            block.has_else |= is_else;
        }
    }

    fn end_branch(&mut self) {
        if let Some(Frame::Block(block)) = self.frames.last_mut() {
            let ended = std::mem::replace(&mut self.folders, block.start.clone());
            block.ends.push(ended);
        }
    }

    fn end_block(&mut self) {
        self.in_pattern = false;
        let top = self.frames.pop_if(|frame| matches!(frame, Frame::Block(_)));
        let Some(Frame::Block(mut block)) = top else {
            return;
        };
        if !block.has_else {
            block.ends.push(block.start);
        }
        self.folders = block
            .ends
            .iter()
            .fold(self.folders.clone(), Folders::agreed);
    }
}

fn words_from<'a>(words: &'a [String], rest: &[String]) -> &'a [String] {
    words
        .get(words.len() - rest.len() - 1..)
        .unwrap_or_default()
}
