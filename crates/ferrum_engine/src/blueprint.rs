//! Visual scripting: a graph of nodes joined by wires, saved as RON.
//!
//! Each node does one small thing when the wire before it arrives: say a line,
//! wait a moment, or nudge the actor the graph is bound to. The graph is a text
//! file like a cinematic, so it can be opened, written and edited anywhere.

use serde::{Deserialize, Serialize};

use ferrum_core::Vec3;

/// What a node does when the wire before it arrives.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub enum Kind {
    /// The start of the graph; nothing enters it.
    Begin,
    /// Say a line.
    Print,
    /// Wait a moment, then go on.
    Wait,
    /// Nudge the bound actor.
    Move,
}

/// One box on the graph: what it does, its numbers, and where it sits.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Node {
    pub id: u32,
    pub kind: Kind,
    /// The line a Print node says.
    #[serde(default)]
    pub text: String,
    /// How long a Wait node waits, in seconds.
    #[serde(default)]
    pub seconds: f32,
    /// How far a Move node nudges, in centimetres.
    #[serde(default = "zero3")]
    pub move_by: [f32; 3],
    /// Where the box sits on the canvas, in pixels.
    #[serde(default)]
    pub x: f32,
    #[serde(default)]
    pub y: f32,
}

/// A wire: the exec out of `from` goes to the exec in of `to`.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Wire {
    pub from: u32,
    pub to: u32,
}

/// A move with nothing in it.
fn zero3() -> [f32; 3] {
    [0.0; 3]
}

/// The whole graph: boxes and the wires between them.
#[derive(Clone, Debug, Deserialize, Serialize, Default)]
pub struct Graph {
    #[serde(default)]
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub wires: Vec<Wire>,
}

impl Graph {
    /// The node a wire leaves.
    pub fn node(&self, id: u32) -> Option<&Node> {
        self.nodes.iter().find(|node| node.id == id)
    }

    /// Where the wire from `id` goes, if anywhere.
    pub fn next(&self, id: u32) -> Option<u32> {
        self.wires.iter().find(|wire| wire.from == id).map(|wire| wire.to)
    }

    /// The node the graph starts at.
    pub fn begin(&self) -> Option<u32> {
        self.nodes.iter().find(|node| node.kind == Kind::Begin).map(|node| node.id)
    }
}

/// Walks a graph in time: one hop per tick, and a Wait held as a timer.
///
/// The runner keeps no state of its own beyond where it is and how long is
/// left of a wait, so a graph can be played, saved and played again.
#[derive(Debug, Default)]
pub struct Runner {
    cursor: Option<u32>,
    timer: f32,
    started: bool,
    lines: Vec<String>,
    moved: Vec<Vec3>,
    done: bool,
}

impl Runner {
    /// Steps the graph by `dt` seconds, moving `at` as the graph asks.
    pub fn run(&mut self, graph: &Graph, at: &mut Vec3, dt: f32) {
        if self.done {
            return;
        }
        if !self.started {
            self.started = true;
            self.cursor = graph.begin();
        }
        if self.timer > 0.0 {
            self.timer -= dt;
            if self.timer > 0.0 {
                return;
            }
        }
        let mut cursor = match self.cursor {
            Some(cursor) => cursor,
            None => {
                self.done = true;
                return;
            }
        };
        loop {
            let Some(node) = graph.node(cursor) else {
                self.cursor = None;
                self.done = true;
                return;
            };
            match node.kind {
                Kind::Begin => {}
                Kind::Print => self.lines.push(node.text.clone()),
                Kind::Wait => {
                    self.timer = node.seconds;
                    self.cursor = graph.next(cursor);
                    return;
                }
                Kind::Move => {
                    let step = Vec3::new(node.move_by[0], node.move_by[1], node.move_by[2]);
                    *at += step;
                    self.moved.push(step);
                }
            }
            match graph.next(cursor) {
                Some(to) => cursor = to,
                None => {
                    self.cursor = None;
                    self.done = true;
                    return;
                }
            }
        }
    }

    /// Whether the graph has run to its end.
    pub fn done(&self) -> bool {
        self.done
    }

    /// The lines the Print nodes have said, in order.
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// The nudges the Move nodes have applied, in order.
    pub fn moved(&self) -> &[Vec3] {
        &self.moved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn demo() -> Graph {
        Graph {
            nodes: vec![
                Node { id: 0, kind: Kind::Begin, text: String::new(), seconds: 0.0, move_by: zero3(), x: 0.0, y: 0.0 },
                Node { id: 1, kind: Kind::Print, text: "hello".into(), seconds: 0.0, move_by: zero3(), x: 0.0, y: 60.0 },
                Node { id: 2, kind: Kind::Wait, text: String::new(), seconds: 1.0, move_by: zero3(), x: 0.0, y: 120.0 },
                Node { id: 3, kind: Kind::Print, text: "world".into(), seconds: 0.0, move_by: zero3(), x: 0.0, y: 180.0 },
                Node { id: 4, kind: Kind::Move, text: String::new(), seconds: 0.0, move_by: [0.0, 0.0, 100.0], x: 0.0, y: 240.0 },
            ],
            wires: vec![
                Wire { from: 0, to: 1 },
                Wire { from: 1, to: 2 },
                Wire { from: 2, to: 3 },
                Wire { from: 3, to: 4 },
            ],
        }
    }

    #[test]
    fn a_graph_survives_the_file() {
        let graph = demo();
        let text = ron::to_string(&graph).unwrap();
        let back: Graph = ron::from_str(&text).unwrap();
        assert_eq!(back.nodes.len(), 5);
        assert_eq!(back.wires.len(), 4);
        assert_eq!(back.node(4).unwrap().move_by, [0.0, 0.0, 100.0]);
        assert_eq!(back.begin(), Some(0));
        assert_eq!(back.next(2), Some(3));
    }

    #[test]
    fn the_runner_walks_the_wires_in_time() {
        let graph = demo();
        let mut runner = Runner::default();
        let mut at = Vec3::ZERO;
        runner.run(&graph, &mut at, 0.0);
        assert_eq!(runner.lines(), ["hello"]);
        assert!(at == Vec3::ZERO);
        runner.run(&graph, &mut at, 0.5);
        runner.run(&graph, &mut at, 0.5);
        runner.run(&graph, &mut at, 0.1);
        assert_eq!(runner.lines(), ["hello", "world"]);
        assert_eq!(at, Vec3::Z * 100.0);
        assert!(runner.done());
        runner.run(&graph, &mut at, 1.0);
        assert_eq!(runner.lines(), ["hello", "world"]);
    }

    #[test]
    fn a_graph_without_a_begin_says_nothing() {
        let graph = Graph { nodes: vec![Node { id: 1, kind: Kind::Print, text: "x".into(), seconds: 0.0, move_by: zero3(), x: 0.0, y: 0.0 }], wires: vec![] };
        let mut runner = Runner::default();
        let mut at = Vec3::ZERO;
        runner.run(&graph, &mut at, 0.1);
        assert!(runner.lines().is_empty());
        assert!(runner.done());
    }
}