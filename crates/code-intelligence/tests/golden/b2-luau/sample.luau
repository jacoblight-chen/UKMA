local function compute(value)
  return value + 1
end

function Graph.add(self, node)
  return self:check(node)
end

function Graph.check(self, node)
  return #node > 0
end
