//! Assisted calculation in the Play zone (TRN-08): the lines the player works
//! out at a position of the game, kept with it.
//!
//! The game goes on meanwhile: the clocks run and the engine thinks, so none
//! of this raises `State::change`. The scores (and which moves were illegal)
//! would give the best move away, so in a game against the engine they come
//! when it's over, or when the player asks.

use std::collections::HashSet;

use chess_core::game::{Game, Nag, NodeId};
use chess_core::notation::san;
use chess_core::position::parse_uci;
use chess_core::shakmaty::{Chess, Position, Role, Square};
use chess_engine::SearchPosition;
use chess_engine::calculation::{Calculation, Grade, Look, Validity, meant, playable, squares};

use super::{Current, Zone, hint, no_game};
use crate::dto::play::{
    PlayAnswerDto, PlayCalculationDto, PlayDto, PlayGradeDto, PlayHintDto, PlayModeDto, PlayStepDto,
};
use crate::error::{AppError, AppResult};
use crate::training::Trainer;

/// How long the engine looks at each position of a line, and at how many
/// moves: the good ones that were missed are among them.
const LOOK_MS: u64 = 400;
const CANDIDATES: u32 = 4;
/// Longer ones aren't calculated by anyone, and would take minutes to score.
const MOST_MOVES: usize = 200;

/// What the player calculated at one position of the game.
pub(super) struct Calc {
    id: u32,
    /// The position is the one after this many moves.
    pub ply: usize,
    /// The same for the engine: the game can be taken back while it's scored.
    from: SearchPosition,
    tree: Calculation,
    /// The step being looked at.
    at: usize,
    /// How often the player had a look at the board.
    peeks: u32,
    /// Put away to go on with later: only the player has it scored.
    minimized: bool,
    stage: Stage,
    error: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Not scored: being entered, or it waits.
    Stored,
    /// To be scored, or on it.
    Wanted,
    Scored,
}

impl Calc {
    /// The position after step `at`, if its line is legal.
    fn search_position(&self, at: usize) -> Option<SearchPosition> {
        let mut search = self.from.clone();
        search.moves.extend(self.tree.moves_to(at)?);
        Some(search)
    }

    fn dto(&self, open: bool) -> PlayCalculationDto {
        let told = self.stage == Stage::Scored;
        let steps = self.tree.steps().map(|(id, s)| {
            let verdict = self.tree.verdict(id).filter(|_| told);
            let (number, white) = self.tree.number(id);
            let before = self.tree.step(s.parent).and_then(|p| p.position.as_ref());
            PlayStepDto {
                id: id as u32,
                parent: s.parent as u32,
                uci: squares(s),
                san: if told && s.validity == Validity::Illegal {
                    meant(s)
                } else {
                    self.tree.text(id, told)
                },
                number,
                white,
                legal: match s.validity {
                    Validity::Legal(_) if told => Some(true),
                    Validity::Illegal if told => Some(false),
                    _ => None,
                },
                grade: verdict.map(|v| grade_dto(v.grade)),
                points: verdict.map(|v| v.points()),
                punishes: verdict.is_some_and(|v| v.punishes),
                better: verdict.and_then(|v| v.better).zip(before).map(|(mv, pos)| san(pos, mv)),
            }
        });
        let (points, most) = if told { self.tree.points() } else { (0, 0) };
        let missed = if told { self.tree.missed() } else { Vec::new() };
        PlayCalculationDto {
            id: self.id,
            ply: self.ply as u32,
            open,
            at: self.at as u32,
            start: self.tree.placement(0),
            board: self.tree.placement(self.at),
            steps: steps.collect(),
            peeks: self.peeks,
            minimized: self.minimized,
            scored: told,
            scoring: self.stage == Stage::Wanted,
            points,
            most,
            illegal: if told { self.illegal() } else { 0 },
            missed: missed.into_iter().map(|mv| san(self.tree.start(), mv)).collect(),
            error: self.error.clone(),
        }
    }

    fn illegal(&self) -> u32 {
        self.tree.steps().filter(|(_, s)| s.validity == Validity::Illegal).count() as u32
    }

    /// "Calculated", with the score once there is one.
    fn label(&self) -> String {
        let (points, most) = self.tree.points();
        if self.stage == Stage::Scored && most > 0 {
            format!("Calculated: {points} of {most} points")
        } else {
            "Calculated".to_owned()
        }
    }

    /// Puts the lines into `game` as variations at `node`; `main` has its main line.
    pub fn write(&self, game: &mut Game, node: NodeId, main: &HashSet<NodeId>) {
        let mut label = Some(self.label());
        self.write_after(0, game, node, main, &mut label);
    }

    fn write_after(
        &self,
        step: usize,
        game: &mut Game,
        node: NodeId,
        main: &HashSet<NodeId>,
        label: &mut Option<String>,
    ) {
        // A move after the game's last would become one of the game's.
        if main.contains(&node) && game.node(node).children.is_empty() {
            let lines = self.lines(step);
            if !lines.is_empty() {
                let what = label.take().unwrap_or_else(|| "Calculated".into());
                add_comment(game, node, &format!("{what}: {}", lines.join("; ")));
            }
            return;
        }
        for (id, s) in self.tree.children(step) {
            let mv = match s.validity {
                Validity::Legal(mv) => mv,
                Validity::Illegal => {
                    // Only the score tells.
                    let text = if self.stage == Stage::Scored {
                        format!("Calculated, but illegal: {}", meant(s))
                    } else {
                        format!("Calculated: {}", squares(s))
                    };
                    add_comment(game, node, &text);
                    continue;
                }
                Validity::Unknown => continue,
            };
            let there = game.find_child(node, mv);
            let child = there.unwrap_or_else(|| game.add_child(node, mv));
            if there.is_none() {
                if main.contains(&node) {
                    game.node_mut(child).comment_before = label.take().unwrap_or_else(|| "Calculated".into());
                }
                let nag = self.tree.verdict(id).filter(|_| self.stage == Stage::Scored).and_then(|v| match v
                    .grade
                {
                    Grade::Best if v.punishes => Some(1),
                    Grade::Imprecise => Some(6),
                    Grade::Blunder => Some(2),
                    Grade::BigBlunder => Some(4),
                    Grade::Best | Grade::Correct => None,
                });
                game.node_mut(child).nags.extend(nag.map(Nag));
            }
            self.write_after(id, game, child, main, label);
        }
    }

    /// The lines after `step` as text, each to its end.
    fn lines(&self, step: usize) -> Vec<String> {
        let ends = self.tree.steps().filter(|&(id, _)| self.tree.children(id).next().is_none());
        ends.filter_map(|(end, _)| {
            let mut path: Vec<usize> = std::iter::successors(Some(end), |&i| {
                self.tree.step(i).map(|s| s.parent).filter(|&p| p != 0)
            })
            .collect();
            path.reverse();
            if step != 0 {
                let from = path.iter().position(|&i| i == step)?;
                path.drain(..=from);
            }
            let words = path.iter().enumerate().map(|(i, &id)| {
                let (number, white) = self.tree.number(id);
                let number = match (white, i) {
                    (true, _) => format!("{number}."),
                    (false, 0) => format!("{number}..."),
                    (false, _) => String::new(),
                };
                let step = self.tree.step(id).expect("a step of the line");
                if self.stage != Stage::Scored {
                    return format!("{number}{}", squares(step));
                }
                let illegal = if step.validity == Validity::Illegal { " (illegal)" } else { "" };
                format!("{number}{}{illegal}", self.tree.text(id, true))
            });
            let line = words.collect::<Vec<_>>().join(" ");
            (!line.is_empty()).then_some(line)
        })
        .collect()
    }
}

fn add_comment(game: &mut Game, node: NodeId, text: &str) {
    let comment = &mut game.node_mut(node).comment_after;
    if !comment.is_empty() {
        comment.push(' ');
    }
    comment.push_str(text);
}

fn grade_dto(grade: Grade) -> PlayGradeDto {
    match grade {
        Grade::Best => PlayGradeDto::Best,
        Grade::Correct => PlayGradeDto::Correct,
        Grade::Imprecise => PlayGradeDto::Imprecise,
        Grade::Blunder => PlayGradeDto::Blunder,
        Grade::BigBlunder => PlayGradeDto::BigBlunder,
    }
}

impl Current {
    pub(super) fn calculations(&self) -> Vec<PlayCalculationDto> {
        let there = self.calcs.iter().filter(|c| c.ply <= self.game.moves().len());
        there.map(|c| c.dto(self.calculating == Some(c.id))).collect()
    }

    /// Drops what was calculated at positions the game no longer has.
    pub(super) fn drop_calculations(&mut self, from: usize) {
        self.calcs.retain(|c| c.ply < from);
        self.stop_calculating_if_gone();
    }

    pub(super) fn stop_calculating_if_gone(&mut self) {
        let plies = self.game.moves().len();
        let open = |c: &Calc| Some(c.id) == self.calculating && c.ply <= plies;
        if !self.calcs.iter().any(open) {
            self.calculating = None;
        }
    }

    fn open_calc(&mut self) -> AppResult<&mut Calc> {
        let open = self.calculating;
        let calc = self.calcs.iter_mut().find(|c| Some(c.id) == open);
        calc.ok_or_else(|| AppError::invalid("there's no calculation going on"))
    }

    /// The scores of finished calculations give nothing away any more.
    fn may_tell(&self) -> bool {
        self.game.is_over() || self.mode != PlayModeDto::Play
    }

    /// Asks for the scores of what's finished, if they can be told; whether
    /// there's something to do.
    pub(super) fn want_scores(&mut self) -> bool {
        let (tell, open) = (self.may_tell(), self.calculating);
        let mut wanted = false;
        for c in &mut self.calcs {
            if tell && !c.minimized && c.stage == Stage::Stored && Some(c.id) != open && c.error.is_none() {
                c.stage = Stage::Wanted;
                wanted = true;
            }
        }
        wanted
    }

    /// The calculations are part of the game that's saved.
    fn note_calculations(&mut self) {
        self.renoted |= !self.handed_over;
    }
}

impl Zone {
    /// Changes a calculation; the game and its clocks go on.
    fn calculation<T>(&self, f: impl FnOnce(&mut Current) -> AppResult<T>) -> AppResult<(T, PlayDto)> {
        let mut state = self.lock();
        state.seq += 1;
        let seq = state.seq;
        let c = state.current.as_mut().ok_or_else(no_game)?;
        let done = f(c)?;
        Ok((done, c.dto(seq)))
    }

    /// Calculates at the position after `ply` moves (None: the last), or goes
    /// on with what's there.
    pub fn calculate(&self, ply: Option<usize>) -> AppResult<PlayDto> {
        // Its lines would tell everything.
        if self.lock().current.as_ref().is_some_and(|c| c.mode == PlayModeDto::Analysis) {
            self.set_mode(PlayModeDto::Off)?;
        }
        let ((), dto) = self.calculation(|c| {
            if c.ask.is_some() || c.checking {
                return Err(AppError::invalid("answer the coach first"));
            }
            c.check_casual()?;
            let ply = ply.unwrap_or(usize::MAX).min(c.game.moves().len());
            let start = c.game.positions()[ply].clone();
            if start.is_game_over() {
                return Err(AppError::invalid("the game is over in this position"));
            }
            let stored = c.calcs.iter().find(|k| k.ply == ply && k.stage == Stage::Stored);
            let id = stored.map(|k| k.id).unwrap_or_else(|| {
                c.calculated += 1;
                let from = c.game.search_position_at(ply);
                c.calcs.push(Calc {
                    from,
                    id: c.calculated,
                    ply,
                    tree: Calculation::new(start),
                    at: 0,
                    peeks: 0,
                    minimized: false,
                    stage: Stage::Stored,
                    error: None,
                });
                c.calculated
            });
            c.calcs.iter_mut().filter(|k| k.id == id).for_each(|k| k.minimized = false);
            c.calculating = Some(id);
            Ok(())
        })?;
        Ok(dto)
    }

    /// Enters a move, legal or not: that's told with the score.
    pub fn calc_move(&self, from: Square, to: Square, promotion: Option<Role>) -> AppResult<PlayAnswerDto> {
        let (asks, state) = self.calculation(|c| {
            let calc = c.open_calc()?;
            if promotion.is_none() && calc.tree.is_promotion(calc.at, from, to) {
                return Ok(true);
            }
            if calc.tree.steps().count() >= MOST_MOVES {
                return Err(AppError::invalid("that's as much as one calculation holds"));
            }
            if from != to {
                calc.at = calc.tree.enter(calc.at, from, to, promotion);
                calc.error = None;
                // So it's saved if the game goes before it's done.
                c.note_calculations();
            }
            Ok(false)
        })?;
        Ok(if asks {
            PlayAnswerDto::NeedsPromotion
        } else {
            PlayAnswerDto::Played { state: Box::new(state) }
        })
    }

    /// Goes to a step of the lines, to go on from there; 0 is the start.
    pub fn calc_goto(&self, step: usize) -> AppResult<PlayDto> {
        let ((), dto) = self.calculation(|c| {
            let calc = c.open_calc()?;
            if calc.tree.step(step).is_some() {
                calc.at = step;
            }
            Ok(())
        })?;
        Ok(dto)
    }

    /// Takes the move just looked at out, with what follows it.
    pub fn calc_undo(&self) -> AppResult<PlayDto> {
        let ((), dto) = self.calculation(|c| {
            let calc = c.open_calc()?;
            if let Some(parent) = calc.tree.step(calc.at).map(|s| s.parent) {
                calc.tree.delete(calc.at);
                calc.at = parent;
                calc.error = None;
                c.note_calculations();
            }
            Ok(())
        })?;
        Ok(dto)
    }

    /// The player had a look at the position the line leads to.
    pub fn calc_peek(&self) -> AppResult<PlayDto> {
        let ((), dto) = self.calculation(|c| {
            c.open_calc()?.peeks += 1;
            Ok(())
        })?;
        Ok(dto)
    }

    /// Ends the calculation. It's kept with the game, and scored as soon as
    /// that gives nothing away; `minimize`d, it waits to be gone on with.
    pub fn calc_done(&self, minimize: bool) -> AppResult<PlayDto> {
        let ((score, save), dto) = self.calculation(|c| {
            c.open_calc()?.minimized = minimize;
            c.calculating = None;
            c.calcs.retain(|k| !k.tree.is_empty());
            c.note_calculations();
            Ok((c.want_scores(), c.renoted && c.saved_at().is_some()))
        })?;
        if score {
            self.score_soon();
        } else if save {
            self.save_soon();
        }
        Ok(dto)
    }

    /// Scores calculation `id` now, whatever it gives away.
    pub fn calc_score(&self, id: u32) -> AppResult<PlayDto> {
        let ((), dto) = self.calculation(|c| {
            let open = c.calculating;
            let calc = c.calcs.iter_mut().find(|k| k.id == id && Some(id) != open);
            let calc = calc.ok_or_else(|| AppError::invalid("finish the calculation first"))?;
            if calc.stage == Stage::Stored {
                (calc.stage, calc.error, calc.minimized) = (Stage::Wanted, None, false);
            }
            Ok(())
        })?;
        self.score_soon();
        Ok(dto)
    }

    /// Forgets calculation `id`.
    pub fn calc_delete(&self, id: u32) -> AppResult<PlayDto> {
        let (save, dto) = self.calculation(|c| {
            c.calcs.retain(|k| k.id != id);
            c.stop_calculating_if_gone();
            c.note_calculations();
            Ok(c.renoted && c.saved_at().is_some())
        })?;
        if save {
            self.save_soon();
        }
        Ok(dto)
    }

    /// The best move of the position the line leads to that isn't entered
    /// yet; None if the good ones all are (blocking).
    pub fn calc_hint(&self) -> AppResult<Option<PlayHintDto>> {
        let (game, config, id, at, pos, search) = {
            let mut state = self.lock();
            let c = state.current.as_mut().ok_or_else(no_game)?;
            let (at, id) = c.open_calc().map(|k| (k.at, k.id))?;
            let calc = c.calcs.iter().find(|k| k.id == id).expect("the open one");
            let Some(search) = calc.search_position(at) else {
                return Err(AppError::invalid("a move of this line is illegal: go back before it"));
            };
            let step = if at == 0 { Some(calc.tree.start()) } else { calc.tree.step(at).and_then(playable) };
            let pos = step.ok_or_else(|| AppError::invalid("the game is over there"))?.clone();
            (c.id, c.config.clone(), id, at, pos, search)
        };
        let trainer = self.coach(game, &config)?;
        let look = look_at(&trainer, &pos, &search).ok_or_else(|| Self::silent(&trainer))?;
        let state = self.lock();
        let calc = state.current.as_ref().and_then(|c| c.calcs.iter().find(|k| k.id == id));
        let missing = calc.map(|k| k.tree.not_entered(at, &look)).unwrap_or_default();
        Ok(missing.first().map(|&mv| hint(&pos, mv)))
    }

    /// Scores what's wanted, on a thread of its own.
    pub(super) fn score_soon(&self) {
        let me = self.me();
        std::thread::spawn(move || {
            let Ok(_one) = me.scoring.lock() else { return };
            while me.score_next() {}
        });
    }

    /// Looks at one position of a calculation that's to be scored; false:
    /// there's none.
    fn score_next(&self) -> bool {
        let (game, config, id, at, pos, search) = {
            let mut state = self.lock();
            let Some(c) = state.current.as_mut() else { return false };
            let Some(calc) = c.calcs.iter_mut().find(|k| k.stage == Stage::Wanted) else { return false };
            let at = calc.tree.to_look_at();
            let to_do = at.and_then(|at| {
                let pos = if at == 0 { calc.tree.start() } else { playable(calc.tree.step(at)?)? };
                Some((at, pos.clone(), calc.search_position(at)?))
            });
            let Some((at, pos, search)) = to_do else {
                calc.stage = Stage::Scored;
                c.note_calculations();
                let save = c.renoted && c.saved_at().is_some();
                drop(state);
                self.tell();
                if save {
                    self.save_soon();
                }
                return true;
            };
            (c.id, c.config.clone(), calc.id, at, pos, search)
        };
        let look = self
            .coach(game, &config)
            .and_then(|trainer| look_at(&trainer, &pos, &search).ok_or_else(|| Self::silent(&trainer)));
        let mut state = self.lock();
        let current = state.current.as_mut().filter(|c| c.id == game);
        let Some(calc) = current.and_then(|c| c.calcs.iter_mut().find(|k| k.id == id)) else { return true };
        match look {
            Ok(look) => calc.tree.looked(at, look),
            Err(e) => {
                (calc.stage, calc.error) = (Stage::Stored, Some(e.message));
                let save = state.current.as_ref().is_some_and(|c| c.renoted && c.saved_at().is_some());
                drop(state);
                self.tell();
                if save {
                    self.save_soon();
                }
            }
        }
        true
    }
}

fn look_at(trainer: &Trainer, pos: &Chess, search: &SearchPosition) -> Option<Look> {
    let found = trainer.search(search, CANDIDATES, LOOK_MS, false)?.lines;
    let lines = found.iter().filter_map(|l| Some((parse_uci(pos, l.pv.first()?)?, l.score?))).collect();
    let look = Look { lines };
    (!look.lines.is_empty()).then_some(look)
}
