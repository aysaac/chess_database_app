import type { BoardImageDto } from "../bindings/BoardImageDto";
import {
  DEFAULT_BOARD_BACKGROUND,
  DEFAULT_BOARD_THEME,
  knownBoardBackground,
  knownBoardTheme,
} from "../boardThemes";
import { prefs } from "./prefs.svelte";

/** Sizes offered for board images (QOL-06), in pixels per side. */
export const IMAGE_SIZES = [
  { size: 320, label: "Small" },
  { size: 480, label: "Medium" },
  { size: 800, label: "Large" },
] as const;

const DEFAULT_IMAGE_SIZE = 480;

/** How the boards look (UI-01), saved with the preferences. */
class BoardPrefs {
  get theme(): string {
    return knownBoardTheme(prefs.get("boardTheme", DEFAULT_BOARD_THEME));
  }

  set theme(id: string) {
    prefs.set("boardTheme", id);
  }

  /** What's around the board in an editor window. */
  get background(): string {
    return knownBoardBackground(prefs.get("boardBackground", DEFAULT_BOARD_BACKGROUND));
  }

  set background(id: string) {
    prefs.set("boardBackground", id);
  }

  /** File and rank labels along the edges. */
  get coordinates(): boolean {
    return prefs.get("boardCoordinates", true);
  }

  set coordinates(on: boolean) {
    prefs.set("boardCoordinates", on);
  }

  /** Dots on the squares the picked-up piece can move to. */
  get legalMoves(): boolean {
    return prefs.get("boardLegalMoves", true);
  }

  set legalMoves(on: boolean) {
    prefs.set("boardLegalMoves", on);
  }

  /** The squares of the last move tinted. */
  get lastMove(): boolean {
    return prefs.get("boardLastMove", true);
  }

  set lastMove(on: boolean) {
    prefs.set("boardLastMove", on);
  }

  /** Width of board images in pixels (QOL-06). */
  get imageSize(): number {
    const size = prefs.get("boardImageSize", DEFAULT_IMAGE_SIZE);
    return IMAGE_SIZES.some((o) => o.size === size) ? size : DEFAULT_IMAGE_SIZE;
  }

  set imageSize(size: number) {
    prefs.set("boardImageSize", size);
  }

  /**
   * How a board image looks: the theme's own colours (not the dimmed
   * dark-mode ones), with coordinates and the last move as on the board.
   */
  imageLook(orientation: "white" | "black"): BoardImageDto {
    const css = getComputedStyle(document.documentElement);
    return {
      size: this.imageSize,
      orientation,
      light: css.getPropertyValue("--board-light-base").trim(),
      dark: css.getPropertyValue("--board-dark-base").trim(),
      coordinates: this.coordinates,
      lastMove: this.lastMove,
    };
  }
}

export const board = new BoardPrefs();
