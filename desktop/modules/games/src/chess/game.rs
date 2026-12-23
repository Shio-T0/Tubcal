//! A game that's kept: who plays, the moves so far, and how it ended.

use super::rules::{End, Line};
use serde::{Deserialize, Serialize};
use shakmaty::{Chess, Color};

/// Who sits across.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "by")]
pub enum Foe {
    Computer { level: u8 },
    /// A friend by invite code: straight to their computer. `code` is there while
    /// the invitation waits (yours), or until it's answered (theirs).
    Code {
        #[serde(default)]
        peer: String,
        #[serde(default)]
        code: String,
    },
    /// A friend in a conversation of the Chat module: which one, and who they are.
    Chat { talk: String, who: String },
    /// A game on lichess.org, by its id there.
    Lichess { game: String },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Mate,
    Stalemate,
    Material,
    Repetition,
    Fifty,
    Resigned,
    Agreed,
    /// The invitation was turned down, or taken back.
    Declined,
    /// Lichess: time ran out, or somebody left.
    Time,
    Left,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Over {
    pub how: How,
    /// None: a draw, or nobody's.
    pub won: Option<bool>,
}

/// What one side asks the other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    #[default]
    Nothing,
    /// "Shall we call it a draw?", made after so many moves.
    Draw(usize),
    /// "May I take that back?": to where so many moves had been made.
    Back(usize),
}

/// Where the two boards stand with each other. Only for friends whose Tubcals
/// talk to one another.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Tie {
    /// The other side is sitting there.
    pub joined: bool,
    /// How many letters you've written in this game, and the last of theirs you read.
    pub sent: u32,
    pub read: u32,
    /// How many times moves were given back.
    pub backs: u32,
    pub mine: Ask,
    pub theirs: Ask,
    /// The last of your letters that's known to have reached them.
    pub reached: u32,
    /// Your last letter couldn't go out: it has to be written again.
    pub lost: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Game {
    pub id: String,
    pub foe: Foe,
    /// The other's name.
    #[serde(default)]
    pub name: String,
    /// You have the white pieces.
    pub white: bool,
    #[serde(default)]
    pub moves: Vec<String>,
    pub began: i64,
    /// When something last happened.
    pub at: i64,
    #[serde(default)]
    pub over: Option<Over>,
    /// They ask you to it, and you haven't said yet.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asked: bool,
    /// How many moves you've seen: what came since is shown to you.
    #[serde(default)]
    pub seen: usize,
    #[serde(default)]
    pub tie: Tie,
    /// Looked back at: what each position is worth to White, in hundredths of
    /// a pawn, a mate as ±(10000 − moves to it).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub worth: Vec<i16>,
    /// And the move the computer would have made there.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub better: Vec<String>,
    /// Where you or they found that move: what the next best was worth.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub next: Vec<Option<i16>>,
}

impl Game {
    pub fn new(id: String, foe: Foe, name: String, white: bool, now: i64) -> Game {
        Game { id, foe, name, white, moves: vec![], began: now, at: now, over: None, asked: false, seen: 0, tie: Tie::default(), worth: vec![], better: vec![], next: vec![] }
    }

    pub fn line(&self) -> Line {
        Line::play(Chess::default(), self.moves.iter().map(String::as_str))
    }

    pub fn you(&self) -> Color {
        if self.white { Color::White } else { Color::Black }
    }

    pub fn computer(&self) -> bool {
        matches!(self.foe, Foe::Computer { .. })
    }

    /// The other side hasn't sat down yet.
    pub fn waiting(&self) -> bool {
        !self.computer() && self.over.is_none() && !self.tie.joined
    }

    pub fn your_turn(&self) -> bool {
        self.over.is_none() && !self.waiting() && (self.moves.len() % 2 == 0) == self.white
    }

    /// The board itself says it's over: a mate, or a draw nobody has to claim.
    pub fn settle(&mut self, line: &Line) {
        if self.over.is_some() {
            return;
        }
        let you = self.you();
        self.over = line.end().map(|e| match e {
            End::Mate(c) => Over { how: How::Mate, won: Some(c == you) },
            End::Stalemate => Over { how: How::Stalemate, won: None },
            End::Material => Over { how: How::Material, won: None },
            End::Repetition => Over { how: How::Repetition, won: None },
            End::Fifty => Over { how: How::Fifty, won: None },
        });
    }

    /// PGN's word for how it ended.
    pub fn result(&self) -> &'static str {
        match self.over {
            None | Some(Over { how: How::Declined, .. }) => "*",
            Some(Over { won: None, .. }) => "1/2-1/2",
            Some(Over { won: Some(w), .. }) => {
                if w == self.white {
                    "1-0"
                } else {
                    "0-1"
                }
            }
        }
    }
}

pub fn new_id() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("the system's random numbers");
    b.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn is_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
