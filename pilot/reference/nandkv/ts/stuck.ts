// The design's dead end: no valid next step was found. The program then stops writing output.

export class Stuck extends Error {
  constructor(why: string) {
    super(`stuck: ${why}`);
  }
}
