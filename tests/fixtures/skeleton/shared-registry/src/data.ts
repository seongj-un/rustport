// Constants another module changes: imported under an alias (`notes as
// log`), through a namespace import (`data.tally`), and handed to a
// function that changes its parameter (`config`). `labels` and `levels`
// are only read.

export interface Floor {
  name: string;
  open: boolean;
}

export const notes: string[] = [];
export const tally = { count: 0 };
export const config = { mode: "a", strict: false };
export const labels = ["x", "y"];
export const levels: Floor[] = [{ name: "ground", open: true }];
