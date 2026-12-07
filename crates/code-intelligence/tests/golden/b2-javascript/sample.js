import { helper } from "./helper";

function compute(value) {
  return helper(value) + 1;
}

class Graph {
  add(node) {
    return this.check(node);
  }
  check(node) {
    return node.length > 0;
  }
}

const LIMIT = 10;
