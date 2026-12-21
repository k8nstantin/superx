# The code rules

`specs/rules/code.xml` binds every agent that writes, changes, reviews or specifies Rust in this repository.

- Before writing or changing Rust, reviewing code, or writing or reviewing a build spec: invoke the skill `code-rules`, which has you read `specs/rules/code.xml` whole. If the skill is not available, read the file itself, from its first line to its last.
- Every number and choice a rule depends on is in the `<parameters>` element at the end of that file. Take the values from there, never from memory. Only the operator changes them.
- A check marked `to-build` is not run by any tool yet. It is still the rule: apply it by reading.
- Every build spec (a file under `specs/`) names `specs/rules/code.xml` as binding, lists it among the files its builder reads, and answers each of its checks of kind `spec`. A spec is reviewed against the file before it is handed to a builder.
- Merged code is brought to the rules only on the operator's order, by the group `existing` of the file.
- When two rules disagree, or a rule cannot be met inside the task: stop and ask.
