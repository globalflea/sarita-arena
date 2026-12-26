import { defineMock } from "@sarita-arena/sdk";
export default defineMock({
  functions: {
    One: () => 1,
    Spin: () => { for (;;) {} },
    Deep: (n) => { const go = (k) => go(k + 1) + 1; return go(n); },
    Greedy: () => { const keep = []; for (;;) keep.push(new Array(100000).fill(7)); },
    Odd: () => () => 1,
  },
});
