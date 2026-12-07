import { helper } from "./helper";

export function compute(value: number): number {
  return helper(value) + 1;
}

class Graph {
  add(node: string): boolean {
    return this.check(node);
  }
  check(node: string): boolean {
    return node.length > 0;
  }
}
