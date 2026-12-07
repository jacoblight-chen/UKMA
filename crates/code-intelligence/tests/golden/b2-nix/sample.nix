{
  hello = {
    description = "A hello world Nix package";
  };
  foo = builtins.interpret "1";
  bar = 1 + 2;
}
