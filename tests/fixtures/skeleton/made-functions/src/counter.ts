export type Step = (by: number) => number;

/** Keeps `total` between the calls of the function it gives. */
export function counter(from: number): Step {
  let total = from;
  return (by) => {
    total += by;
    return total;
  };
}

export const shared = counter(100);
