/** A choice in a picker of swatches. */
export interface Swatch {
  id: string;
  label: string;
}

/** Swatches shown together, under a heading if it has one. */
export interface SwatchGroup {
  label?: string;
  swatches: Swatch[];
}

export const DEFAULT_BOARD_THEME = "tournament";

/** The board colour themes (UI-01); the colours are in board-theme.css. */
export const BOARD_THEME_GROUPS: SwatchGroup[] = [
  {
    label: "Standard",
    swatches: [
      { id: "tournament", label: "Tournament green" },
      { id: "walnut", label: "Walnut" },
      { id: "slate", label: "Slate blue" },
      { id: "stone", label: "Stone grey" },
      { id: "coral", label: "Coral" },
      { id: "fritz-green", label: "Fritz green" },
    ],
  },
  {
    label: "Lichess",
    swatches: [
      { id: "lichess-brown", label: "Brown" },
      { id: "lichess-blue", label: "Blue" },
      { id: "lichess-green", label: "Green" },
      { id: "lichess-purple", label: "Purple" },
      { id: "lichess-purple-diag", label: "Purple diagonal" },
      { id: "lichess-pink", label: "Pink pyramid" },
      { id: "lichess-ic", label: "IC" },
      { id: "lichess-green-plastic", label: "Green plastic" },
      { id: "lichess-blue2", label: "Blue 2" },
      { id: "lichess-blue3", label: "Blue 3" },
      { id: "lichess-canvas", label: "Canvas" },
      { id: "lichess-blue-marble", label: "Blue marble" },
      { id: "lichess-wood", label: "Wood" },
      { id: "lichess-wood2", label: "Wood 2" },
      { id: "lichess-wood3", label: "Wood 3" },
      { id: "lichess-wood4", label: "Wood 4" },
      { id: "lichess-maple", label: "Maple" },
      { id: "lichess-maple2", label: "Maple 2" },
      { id: "lichess-horsey", label: "Horsey" },
      { id: "lichess-leather", label: "Leather" },
      { id: "lichess-marble", label: "Marble" },
      { id: "lichess-olive", label: "Olive" },
      { id: "lichess-grey", label: "Grey" },
      { id: "lichess-metal", label: "Metal" },
      { id: "lichess-newspaper", label: "Newspaper" },
    ],
  },
  {
    label: "chess.com",
    swatches: [
      { id: "chesscom-green", label: "Green" },
      { id: "chesscom-brown", label: "Brown" },
      { id: "chesscom-blue", label: "Blue" },
      { id: "chesscom-dark-blue", label: "Dark blue" },
      { id: "chesscom-purple", label: "Purple" },
      { id: "chesscom-pink", label: "Pink" },
      { id: "chesscom-red", label: "Red" },
      { id: "chesscom-orange", label: "Orange" },
      { id: "chesscom-tan", label: "Tan" },
      { id: "chesscom-sky", label: "Sky" },
      { id: "chesscom-icy-sea", label: "Icy sea" },
      { id: "chesscom-tournament", label: "Tournament" },
      { id: "chesscom-bubblegum", label: "Bubblegum" },
      { id: "chesscom-checkers", label: "Checkers" },
      { id: "chesscom-light", label: "Light" },
    ],
  },
];

const THEME_IDS = new Set(BOARD_THEME_GROUPS.flatMap((g) => g.swatches.map((t) => t.id)));

/** `id` if there is such a theme, or else the default. */
export function knownBoardTheme(id: string): string {
  return THEME_IDS.has(id) ? id : DEFAULT_BOARD_THEME;
}

export const DEFAULT_BOARD_BACKGROUND = "plain";

/** What's around the board (UI-01); the colours are in board-background.css. */
export const BOARD_BACKGROUNDS: Swatch[] = [
  { id: "plain", label: "Plain" },
  { id: "green", label: "Green" },
  { id: "blue", label: "Blue" },
  { id: "burgundy", label: "Burgundy" },
  { id: "purple", label: "Purple" },
  { id: "sand", label: "Sand" },
  { id: "grey", label: "Grey" },
  { id: "charcoal", label: "Charcoal" },
  { id: "oak", label: "Oak" },
  { id: "walnut", label: "Walnut" },
  { id: "ebony", label: "Ebony" },
  { id: "steel", label: "Steel" },
  { id: "gunmetal", label: "Gunmetal" },
  { id: "dark-green", label: "Dark green" },
];

/** `id` if there is such a background, or else the default. */
export function knownBoardBackground(id: string): string {
  return BOARD_BACKGROUNDS.some((b) => b.id === id) ? id : DEFAULT_BOARD_BACKGROUND;
}
