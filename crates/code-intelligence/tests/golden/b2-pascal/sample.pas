program Demo;

procedure Compute(Value: Integer);
begin
  WriteLn(Value);
end;

function Helper(Value: Integer): Integer;
begin
  Result := Value + 1;
end;
