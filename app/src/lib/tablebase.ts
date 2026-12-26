// The Tablebase panel's lookups (NET-07) without the framework, so `npm test`
// can run them: only the newest question counts.

/** What a failed lookup says, and for which position. */
export type LookupFailure = { fen: string; message: string; code: string | null };

/**
 * Asks for one position at a time and keeps the newest answer. A question
 * asked while an older one is in flight makes the older one stale, even if
 * it's for the position already shown: its answer is dropped.
 */
export class Lookup<T extends { fen: string }> {
  data: T | null = null;
  failed: LookupFailure | null = null;
  loading = false;
  #seq = 0;

  #ask: () => Promise<T>;
  #onChange: () => void;
  #describe: (e: unknown) => { message: string; code: string | null };

  constructor(
    ask: () => Promise<T>,
    onChange: () => void,
    describe: (e: unknown) => { message: string; code: string | null },
  ) {
    this.#ask = ask;
    this.#onChange = onChange;
    this.#describe = describe;
  }

  /** Makes sure the answer for `fen` is there, asking if it isn't. */
  async refresh(fen: string) {
    // Before anything else: whatever is in flight is for an older question.
    const seq = ++this.#seq;
    if (this.data?.fen === fen) {
      this.loading = false;
      this.#onChange();
      return;
    }
    this.loading = true;
    this.#onChange();
    try {
      const data = await this.#ask();
      if (seq !== this.#seq) return;
      this.data = data;
      this.failed = null;
    } catch (e) {
      // In the panel, not a notice: it would come back at every move.
      if (seq === this.#seq) this.failed = { fen, ...this.#describe(e) };
    } finally {
      if (seq === this.#seq) {
        this.loading = false;
        this.#onChange();
      }
    }
  }

  /** Forgets a failure (before asking again). */
  clearFailure() {
    this.failed = null;
    this.#onChange();
  }

  /** Whether a failure is worth a "Try again": the position itself wasn't the problem. */
  static retryable(f: LookupFailure): boolean {
    return f.code !== "invalidInput";
  }
}
