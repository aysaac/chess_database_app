// The Play zone's commands (PLAY-13), page by page as Fritz's ribbon has
// them: the first version's, from the approved mockup (AGENTS.md links it).
// Each is a thunk's worth of state, so the ribbon reads them in a $derived.
import { getCurrentWindow } from "@tauri-apps/api/window";
import { open } from "@tauri-apps/plugin-dialog";
import type { MedalDto } from "../../bindings/MedalDto";
import { MOVE_NAGS, nagSymbol, POSITION_NAGS } from "../../format";
import type { IconName } from "../../icons/lucide";
import { appearance } from "../../stores/appearance.svelte";
import { board } from "../../stores/board.svelte";
import { book } from "../../stores/book.svelte";
import { db, inDocuments } from "../../stores/db.svelte";
import { play, type LayoutChoice, type PlayDialog, type Shown } from "../../stores/play.svelte";

export type MenuItem = { label: string; run: () => unknown; on?: boolean; off?: boolean; icon?: IconName };
export type Command =
  | { kind: "button"; icon: IconName; label: string; title: string; run: () => unknown; off?: boolean; on?: boolean }
  | { kind: "check"; label: string; title: string; on: boolean; run: (on: boolean) => unknown; off?: boolean }
  | { kind: "menu"; icon: IconName; label: string; title: string; items: MenuItem[]; off?: boolean }
  | { kind: "gallery"; icon: IconName; label: string; title: string; what: "squares" | "table" }
  | { kind: "resign"; label: string };
/** Large commands stand alone; a list is a column of small ones. */
export type Group = { label: string; commands: (Command | Command[])[] };
export type Page = { id: string; label: string; groups: Group[] };

type Rest = { off?: boolean; on?: boolean };
const button = (icon: IconName, label: string, title: string, run: () => unknown, rest: Rest = {}): Command => ({
  kind: "button", icon, label, title, run, ...rest,
});
const check = (label: string, title: string, on: boolean, run: (on: boolean) => unknown, off = false): Command => ({
  kind: "check", label, title, on, run, off,
});
const menu = (icon: IconName, label: string, title: string, items: MenuItem[], off = false): Command => ({
  kind: "menu", icon, label, title, items, off,
});
const opens = (dialog: PlayDialog) => () => (play.dialog = dialog);
const shows = (label: string, title: string, what: Shown): Command =>
  check(label, title, play.shows(what), (on) => play.show(what, on));

const MEDALS: [string, MedalDto][] = [
  ["Best game", "bestGame"],
  ["Novelty", "novelty"],
  ["Tactics", "tactics"],
  ["Sacrifice", "sacrifice"],
  ["Endgame", "endgame"],
];
const LAYOUTS: [string, LayoutChoice][] = [
  ["Standard", "standard"],
  ["Big notation", "notation"],
  ["Big engine", "engine"],
  ["Board only", "board"],
  ["Board and clock", "clock"],
  ["All windows", "all"],
];

/** Builds a book from a database's games: the database first, then what goes in. */
async function newBook() {
  const path = await open({ directory: true, title: "Choose the database to make a book from", defaultPath: await inDocuments() });
  if (typeof path !== "string") return;
  await db.openAt(path);
  if (db.info) play.dialog = "build-book";
}

function switchTheme() {
  const dark =
    appearance.theme === "dark" || (appearance.theme === "system" && matchMedia("(prefers-color-scheme: dark)").matches);
  appearance.theme = dark ? "light" : "dark";
}

export function fileMenu(): MenuItem[] {
  const none = !play.inGame || !play.game!.moves.length;
  return [
    { icon: "file-plus", label: "New", off: play.serious, run: () => play.another() },
    { icon: "folder-open", label: "Open…", off: play.serious, run: () => play.openFile() },
    { icon: "save", label: "Save", off: none, run: () => play.save() },
    { icon: "save-plus", label: "Save game as…", off: none, run: () => play.saveAs() },
    { icon: "database", label: "Go to the database app", off: play.serious, run: () => play.analyse() },
    { icon: "settings-2", label: "Options…", run: opens("options") },
    { icon: "circle-slash", label: "Close", run: () => getCurrentWindow().close() },
  ];
}

/** While a rated game goes on there's only this page, as in Fritz (PLAY-06). */
function ratedPage(): Page[] {
  const g = play.game!;
  return [
    {
      id: "home",
      label: "Rated game",
      groups: [
        {
          label: "Game",
          commands: [
            g.rated!.canCancel
              ? button("circle-slash", "Cancel", "Leave the game without a result: it doesn’t count yet", () => play.cancel())
              : { kind: "resign", label: "Resign" },
            button("scale", "Offer draw", "Offer draw", () => play.offerDraw(), { off: !play.canOfferDraw }),
          ],
        },
        { label: "Board", commands: [button("arrow-up-down", "Flip board", "Flip board (Ctrl+F)", () => play.flip())] },
      ],
    },
  ];
}

export function pages(): Page[] {
  const classic = play.style === "classic";
  const g = play.game;
  const inGame = play.inGame;
  const { nags } = play.note;
  const noMove = !inGame || !play.ply;
  const noHelp = !play.canAsk;
  if (play.serious) return ratedPage();
  return [
    {
      id: "home",
      label: "Home",
      groups: [
        {
          label: "Clipboard",
          commands: [
            button("clipboard-paste", "Paste game", "Look at the game (PGN) on the clipboard, or play on from it", () => play.pasteGame()),
            [
              button("grid-3x3", "Paste position", "Play from the FEN on the clipboard", () => play.pastePosition()),
              button("copy", "Copy game", "Copy the game as PGN", () => play.copyGame(), { off: !inGame }),
              button("clipboard-copy", "Copy position", "Copy the position’s FEN", () => play.copyPosition()),
            ],
          ],
        },
        {
          label: "Game",
          commands: [
            button("undo-2", "Take back", "Take back your last move (Ctrl+Z)", () => play.takeBack(), { off: !play.canTakeBack }),
            button("redo-2", "Replay move", "Play the moves taken back again (Ctrl+Y)", () => play.replay(), { off: !play.canReplay }),
            button("arrow-up", "Move now", "The engine moves at once. On your turn it plays your move, and you take the other side", () => play.moveNow(), { off: !play.canMoveNow }),
            [
              { kind: "resign", label: "Resign" },
              button("scale", "Offer draw", "Offer draw", () => play.offerDraw(), { off: !play.canOfferDraw }),
              check("Stop clocks", "Pause the game; a move lets the clocks go on", inGame && !!g?.clocks.stopped, (on) => play.stopClocks(on), !play.against),
            ],
          ],
        },
        {
          label: "Levels",
          commands: [
            menu("file-plus", "New game", "Start another game (Ctrl+N)", [
              { label: "New game", run: () => play.another() },
              ...(classic ? [{ label: "Opponent and time…", run: () => play.prepare() }] : []),
              { label: "Position setup…", run: opens("position") },
            ]),
            button("user-round", "Select opponent", "Eight opponents, each with its own way of playing", opens("opponent"), { off: !play.engine || play.held || !!play.calc }),
            menu("history", "Levels", "Start a game with other times", [
              { label: "Blitz game…", run: opens("blitz") },
              { label: "Long game…", run: opens("long") },
              { label: "Fixed time…", run: opens("time") },
              { label: "Fixed depth…", run: opens("depth") },
            ]),
          ],
        },
        {
          label: "Coach",
          commands: [
            button("microscope", "Infinite analysis", "The engine analyses the position and doesn’t play", () => play.toggleAnalysis(), { on: play.analysing, off: play.held || !!play.calc || !play.engine }),
            button("lightbulb", "Hint", classic ? "Advice on the position" : "A piece to look at, then the move", () => play.hint(), { off: noHelp }),
            [
              button("circle-help", "Suggestion", "Show a move to play", () => play.suggest(), { off: noHelp }),
              button("circle-alert", "Threat", "What the opponent wants to do", () => play.threat(), { off: noHelp }),
              check("Coach is watching", "Warns you before a mistake", play.coach, (on) => play.setCoach(on)),
            ],
          ],
        },
        {
          label: "Database",
          commands: [
            button("database", "Database", "Open the database app, with this game if there is one", () => play.analyse()),
            [
              button("square-pen", "Edit game data…", "The event, site and round saved with the game", opens("details"), { off: !inGame }),
              button("arrow-right", "Load next game", "Look at the game you played after this one", () => play.load({ kind: "next" })),
              button("arrow-left", "Load previous game", "Look at the game you played before this one", () => play.load({ kind: "previous" })),
            ],
          ],
        },
      ],
    },
    {
      id: "insert",
      label: "Insert",
      groups: [
        {
          label: "Annotations",
          commands: [
            button("message-square-reply", "Text before move", "Write before the move looked at", opens("text-before"), { off: noMove }),
            button("message-square-text", "Text after move", "Write after the move looked at", opens("text-after"), { off: noMove }),
            menu(
              "medal",
              "Annotations",
              "Mark the game with a medal",
              MEDALS.map(([label, id]) => ({ label, on: g?.medals.includes(id), run: () => play.medal(id) })),
              !inGame,
            ),
            [
              menu(
                "circle-alert",
                "Set mark",
                "How good the move is",
                MOVE_NAGS.map((n) => ({ label: `${nagSymbol(n.nag)}  ${n.label}`, on: nags.includes(n.nag), run: () => play.mark(n.nag) })),
                noMove,
              ),
              menu(
                "scale",
                "Set evaluation",
                "Who stands better after the move",
                POSITION_NAGS.map((n) => ({ label: `${nagSymbol(n.nag)}  ${n.label}`, on: nags.includes(n.nag), run: () => play.mark(n.nag) })),
                noMove,
              ),
            ],
          ],
        },
        { label: "Position", commands: [button("grid-3x3", "Position setup", "Set up a position to play from", opens("position"))] },
      ],
    },
    {
      id: "board",
      label: "Board",
      groups: [
        {
          label: "Board",
          commands: [
            button("arrow-up-down", "Flip board", "Flip board (Ctrl+F)", () => play.flip()),
            [
              check("Coordinates", "Show the coordinates around the board", board.coordinates, (on) => (board.coordinates = on)),
              check("Legal moves", "Show where the picked-up piece can move", board.legalMoves, (on) => (board.legalMoves = on)),
              check("Last move", "Highlight the last move", board.lastMove, (on) => (board.lastMove = on)),
            ],
          ],
        },
        {
          label: "Board 2D",
          commands: [
            { kind: "gallery", icon: "grid-2x2", label: "Squares", title: `The colours of the squares in the ${classic ? "Classic" : "Modern"} style`, what: "squares" },
            { kind: "gallery", icon: "image", label: "Table", title: `What the board lies on in the ${classic ? "Classic" : "Modern"} style`, what: "table" },
          ],
        },
        {
          label: "Clocks",
          commands: [
            menu("history", "Clocks", "How the clocks look", [
              { label: "Double digital", on: play.shows("double"), run: () => play.show("double", true) },
              { label: "Digital", on: !play.shows("double"), run: () => play.show("double", false) },
              ...(classic
                ? [
                    { label: "In their own window", on: !play.clocksAtBoard, run: () => showClocks(false) },
                    { label: "At the board", on: play.clocksAtBoard, run: () => showClocks(true) },
                  ]
                : []),
            ]),
            [shows("Difference", "Show who is ahead on the clock", "difference")],
          ],
        },
      ],
    },
    {
      id: "training",
      label: "Training",
      groups: [
        {
          label: "Training levels",
          commands: [
            button("medal", "Rated game", "A serious game that counts for your rating", () => play.openRated(), { off: !play.canRate }),
            button("trophy", "Your ratings", "Your rating at each time control, and the games it’s from", opens("ratings")),
          ],
        },
        {
          label: "Calculation",
          commands: [button("brain", "Assisted calculation", "Work out lines while the pieces stand still; they’re kept and scored", () => play.calculate(), { off: !play.canCalculate })],
        },
        { label: "Games", commands: [button("swords", "Theme blitz", "Games that always start from the same opening or position", () => play.openTheme(), { off: !play.engine })] },
      ],
    },
    {
      id: "analysis",
      label: "Analysis",
      groups: [
        {
          label: "Analysis",
          commands: [
            button("badge-alert", "Blunder check", "Open the game in the database app and check every move with the engine", () => play.analyse("blunderCheck"), { off: !inGame || !g?.moves.length || play.held }),
          ],
        },
      ],
    },
    {
      id: "opening",
      label: "Opening",
      groups: [
        {
          label: "Openings book",
          commands: [
            button("book", "Book options", "Which book the engine plays from, and for how long", opens("book")),
            menu("book-plus", "Openings book", "Make a book, or load another", [
              { label: "New book…", run: newBook },
              { label: "Load book…", run: () => book.openDialog() },
            ]),
          ],
        },
        {
          label: "Openings",
          commands: [
            button("database-search", "Find position", "Look the position up in the reference database, in the database app", () => play.analyse("reference"), { off: noMove || play.held }),
          ],
        },
      ],
    },
    {
      id: "engine",
      label: "Engine",
      groups: [
        {
          label: "Engine",
          commands: [
            button("cpu", "Change main engine", "Choose the engine that analyses and advises (F3)", opens("engines")),
            [
              button("settings-2", "Engine management", "The engines on this computer and their options", opens("engines")),
              button("plus", "Create UCI engine", "Add an engine program", opens("add-engine")),
              check("Switch off engine", "The engine doesn’t answer your moves", inGame && play.mode === "off", (on) => play.setMode(on ? "off" : "play"), !inGame || play.held),
            ],
          ],
        },
      ],
    },
    {
      id: "view",
      label: "View",
      groups: [
        {
          label: "Style",
          commands: [
            button("app-window", "Modern", "The board and one panel beside it, like Chess.com and Lichess", () => (play.style = "modern"), { on: !classic }),
            button("panel-right", "Classic", "The ribbon and panes, like Fritz", () => (play.style = "classic"), { on: classic }),
          ],
        },
        classic
          ? {
              label: "Panes",
              commands: [
                [
                  check("Clock window", "The clocks in a pane of their own", play.shows("clocks") && !play.clocksAtBoard, (on) => (on ? showClocks(false) : play.show("clocks", false))),
                  check("Clocks at the board", "The players and clocks above and below the board, as in Modern", play.clocksAtBoard, showClocks),
                  shows("Notation", "The moves and the openings book", "notation"),
                ],
                [
                  shows("Main engine window", "What the engine thinks", "engine"),
                  shows("Evaluation profile", "The evaluation of each engine move", "profile"),
                  shows("Status bar", "Show the line at the bottom", "status"),
                ],
              ],
            }
          : {
              label: "Show",
              commands: [
                [
                  shows("Clocks", "Show the clocks", "clocks"),
                  shows("Captured pieces", "Show what each player took", "captured"),
                  shows("Evaluation bar", "Beside the board while the engine analyses", "bar"),
                ],
                [shows("Status bar", "Show the line at the bottom", "status")],
              ],
            },
        ...(classic
          ? [
              {
                label: "Default layout",
                commands: [
                  menu("layout-dashboard", "Standard layouts", "Arrange the panes", LAYOUTS.map(([label, id]) => ({ label, run: () => play.setLayout(id) }))),
                  [button("refresh-cw", "Factory settings", "The panes as they were at first", () => play.setLayout("standard"))],
                ],
              } satisfies Group,
            ]
          : []),
        { label: "App", commands: [button("sun-moon", "Light or dark", "Switch between light and dark", switchTheme)] },
      ],
    },
    {
      id: "help",
      label: "Help",
      groups: [{ label: "Help", commands: [button("circle-help", "About", "What the Play zone is", opens("about"))] }],
    },
  ];
}

/** Classic: the clocks at the board or in their pane, shown either way. */
function showClocks(atBoard: boolean) {
  play.clocksAtBoard = atBoard;
  play.show("clocks", true);
}
