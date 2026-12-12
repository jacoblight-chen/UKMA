import io

s = io.open(
    r"e:\memory\UKMA\crates\ukma-contracts\src\generated\operations.rs",
    encoding="utf-8",
).read()
i = s.find('operation_id: "code.cancel_analysis_job"')
print(s[i:i + 1000])
