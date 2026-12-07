#include <cstdio>

struct Point {
  int x;
  int y;
};

void compute(const Point *points, int count) {
  printf("%d\n", points[0].x);
}
