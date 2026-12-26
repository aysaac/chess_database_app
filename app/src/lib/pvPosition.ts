// The position after a move of an engine line (ENG-06), worked out in the
// page from the line's start position and its UCI moves, so a hover preview
// needs no round trip and never touches the main board. Kept free of Svelte
// and Tauri so `npm test` can run it (pvPosition.test.ts). Only the piece
// placement is tracked: that's all a view-only board draws. Engine lines are
// legal, so no rules are checked; a move that doesn't fit the position (a
// line for another position) gives null.

const FILES = "abcdefgh";

type Board = (string | null)[]; // 64 squares, a8 first (FEN order)

function parsePlacement(fen: string): Board | null {
  const rows = (fen.split(" ")[0] ?? "").split("/");
  if (rows.length !== 8) return null;
  const board: Board = [];
  for (const row of rows) {
    let n = 0;
    for (const ch of row) {
      if (ch >= "1" && ch <= "8") {
        for (let i = 0; i < Number(ch); i++) board.push(null);
        n += Number(ch);
      } else if ("pnbrqkPNBRQK".includes(ch)) {
        board.push(ch);
        n += 1;
      } else return null;
    }
    if (n !== 8) return null;
  }
  return board;
}

function placementOf(board: Board): string {
  const rows: string[] = [];
  for (let r = 0; r < 8; r++) {
    let row = "";
    let empty = 0;
    for (let f = 0; f < 8; f++) {
      const p = board[r * 8 + f];
      if (p) {
        if (empty) row += empty;
        empty = 0;
        row += p;
      } else empty++;
    }
    rows.push(row + (empty || ""));
  }
  return rows.join("/");
}

/** Index in FEN order of a square name like "e4", or -1. */
function square(name: string): number {
  const f = FILES.indexOf(name[0] ?? "");
  const r = Number(name[1]);
  if (f < 0 || !(r >= 1 && r <= 8)) return -1;
  return (8 - r) * 8 + f;
}

/**
 * Plays one UCI move on a board in place. Castling is the king's two-square
 * step, en passant a pawn's diagonal step onto an empty square. Returns
 * false when there's no piece to move.
 */
function play(board: Board, uci: string): boolean {
  const from = square(uci.slice(0, 2));
  const to = square(uci.slice(2, 4));
  if (from < 0 || to < 0) return false;
  const piece = board[from];
  if (!piece) return false;
  const lower = piece.toLowerCase();
  const white = piece === piece.toUpperCase();
  const own = board[to];
  const takesOwnRook = lower === "k" && own !== null && own === (white ? "R" : "r");
  if (takesOwnRook) {
    // Castling as Chess960 writes it, king takes its own rook (the app sends
    // standard notation, but don't draw a wrong board if one gets here):
    // the king and that rook land on the g/f or c/d files.
    const rank = Math.floor(from / 8) * 8;
    const kingside = to % 8 > from % 8;
    board[from] = null;
    board[to] = null;
    board[rank + (kingside ? 6 : 2)] = piece;
    board[rank + (kingside ? 5 : 3)] = own;
    return true;
  }
  if (lower === "k" && Math.abs((to % 8) - (from % 8)) === 2) {
    // Castling: the rook jumps over the king.
    const rank = Math.floor(from / 8) * 8;
    const kingside = to % 8 > from % 8;
    board[rank + (kingside ? 7 : 0)] = null;
    board[rank + (kingside ? 5 : 3)] = white ? "R" : "r";
  } else if (lower === "p" && from % 8 !== to % 8 && !board[to]) {
    board[Math.floor(from / 8) * 8 + (to % 8)] = null; // en passant
  }
  const promo = uci[4];
  board[to] = promo && "nbrq".includes(promo.toLowerCase()) ? (white ? promo.toUpperCase() : promo.toLowerCase()) : piece;
  board[from] = null;
  return true;
}

/** What a board needs to show a move of a line. */
export type PvStep = { fen: string; lastMove: [string, string] | undefined };

/**
 * The piece placement (a FEN's first field, all a view-only board needs)
 * after the first `upto + 1` moves of `moves` (UCI) from `startFen`, with the
 * last move's squares, or null for an index outside the line or a move that
 * doesn't fit the position.
 */
export function positionAfter(startFen: string, moves: readonly string[], upto: number): PvStep | null {
  if (!Number.isInteger(upto) || upto < 0 || upto >= moves.length) return null;
  const board = parsePlacement(startFen);
  if (!board) return null;
  for (let i = 0; i <= upto; i++) if (!play(board, moves[i])) return null;
  const last = moves[upto];
  return { fen: placementOf(board), lastMove: [last.slice(0, 2), last.slice(2, 4)] };
}
