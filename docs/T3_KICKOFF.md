# Mediarr in T3 Code

[AGENTS.md](../AGENTS.md) defines the project workflow and safety rules. This guide is for starting or resuming work in T3.

## Start or resume

1. Open the existing Mediarr project and reuse its Claude development and GPT review threads where available. Verify the worktree and current state using [STATUS.md](STATUS.md).
2. Give Claude the desired outcome and any scope limits. Claude coordinates the work and sends GPT a review packet at meaningful checkpoints or before major changes.
3. Use direct T3 handoff when supported. If it is unavailable, keep a short handoff in the repository. Forward it only when an independent decision or acceptance is needed.

## Claude development prompt

```text
Lead routine Mediarr development within the approved phase. Read AGENTS.md, STATUS.md and the relevant requirements and decisions. Inspect the worktree and preserve existing edits. Scope related tasks, make reversible implementation decisions, run the applicable quality gates and record actual outcomes. Maintain STATUS.md, applicable decisions and documentation, and PROGRESS.md. Use the dashboard and screenshot workflow in PROGRESS.md.

Request GPT review at meaningful acceptance checkpoints and before major architecture or critical security, file-safety, durability or ownership changes. Send the relevant diff or exact changed paths, acceptance criteria, actual test and benchmark evidence, and open risks. Continue approved work that does not depend on a pending decision. Follow the owner hard stops in AGENTS.md.
```

## GPT review prompt

```text
Review Claude's Mediarr checkpoint against AGENTS.md and the relevant requirements and decisions. Read the focused diff, tests and actual results. Independently verify targeted cases when a critical boundary, a failure or an evidence gap warrants it. Reuse valid results for unchanged coverage. Return acceptance or concrete findings directly to Claude. Leave routine coordination, implementation, testing and dashboard reporting with Claude. Escalate only decisions that require owner approval.
```

Use short, evidence-based handoffs. Claude reports completed milestones and launch instructions through the [progress log](PROGRESS.md) and mirrors them to the reporting thread when T3 supports posting without an agent run.
