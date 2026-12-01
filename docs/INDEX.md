# SchemKit documentation map

Entry point for everything under `docs/`. Living documents are kept honest on
purpose; reports that describe an earlier state carry a banner saying so.

## Living

| File | What it is |
|------|------------|
| [`PROJECT_STATE.md`](PROJECT_STATE.md) | Current technical state: models, analyses, CLI/UI surface, limitations, test coverage. **The single source of "what the engine does today"** — where it and `README.md` disagree, it wins. |
| [`../README.md`](../README.md) / [`../STATUS.md`](../STATUS.md) | Quick start, capability table, verification status. `STATUS.md` §Roadmap holds the only numbered roadmap; `PROJECT_STATE.md` §Next milestone repeats it verbatim. |
| [`../CHANGELOG.md`](../CHANGELOG.md) | Dated changes. Its per-entry test counts are historical by design. |

## Architecture decision records

One file per decision that constrains the code. Each carries a `Status:` line.

| ADR | Decision |
|-----|----------|
| [`adr/ADR-001-kicad-symbol-transform.md`](adr/ADR-001-kicad-symbol-transform.md) | KiCAD symbol geometry: rotate first, then mirror. |
| [`adr/ADR-002-ground-nets-and-net-ties.md`](adr/ADR-002-ground-nets-and-net-ties.md) | Ground policy: most-used ground becomes node `0`, other grounds stay named and are bridged only by net ties. |
| [`adr/ADR-003-behavioural-and-current-source-sign.md`](adr/ADR-003-behavioural-and-current-source-sign.md) | The sign convention of current-pushing elements, now SPICE-compatible (the ADR itself is superseded). |
| [`adr/ADR-004-netlist-hierarchy-flattening.md`](adr/ADR-004-netlist-hierarchy-flattening.md) | Netlist hierarchy is flattened textually, with the residual contracts that implies (name collisions are errors, recursion is rejected). |

## Audits (`audit/`)

Dated, independent passes over the tree. Each report states what it checked,
what it disproved, and what it could not verify. Unlike `global-audit/`, these
are not marked as historical — but each is scoped to its own date, so a later
audit supersedes an earlier one rather than "correcting" it.

Шесть параллельных проходов, по одному на зону владения файлами, чтобы никто
не правил чужой файл; затем сводный проход по документации.

| Файл | Зона (файлы) | Что проверял |
|------|--------------|--------------|
| [`audit/01-solver-models.md`](audit/01-solver-models.md) | `solver.rs`, `mna.rs`, `complex.rs` | MNA и выбор пивота, DC/transient/AC, ограничители переходов, все модели устройств, честность отказов. |
| [`audit/02-netlist-frontend.md`](audit/02-netlist-frontend.md) | `netlist.rs`, `expr.rs`, `unit.rs` | Формы элементов и карточек `.model`, директивы, выражения, суффиксы, сериализация, иерархия. |
| [`audit/03-kicad-pcb.md`](audit/03-kicad-pcb.md) | `kicad.rs`, `pcb.rs` | Геометрия выводов, `lib_symbols` против полей инстанса, сети, паритет с платой, экспорт netlist. Оракул — `kicad-cli 10.0.6`. |
| [`audit/04-cli-ui-measure.md`](audit/04-cli-ui-measure.md) | `measure.rs`, `results.rs`, `cli`, `plot`, `ui` | Арифметика `.meas`, CSV/JSON, флаги и коды возврата CLI, контракты plot и UI. |
| [`audit/05-tests-coverage.md`](audit/05-tests-coverage.md) | все тесты | Мутационное покрытие по файлам, вакуумные тесты, `pub fn` без тестов. Его 12 предложенных тестов применены: `crates/schemkit-core/tests/audit_gaps.rs`. |
| [`audit/06-docs-truth.md`](audit/06-docs-truth.md) | все `.md` | Каждое утверждение против кода: что неверно, что непроверяемо, что переписано. |

Отчёты описывают дерево на дату прохода; более поздний проход заменяет более
ранний, а не «исправляет» его. Числа в отчётах перепроверяются командой,
указанной рядом с ними.

## Планы (`plan/`)

| Файл | Что |
|------|-----|
| [`PLAN-next-mission.md`](../PLAN-next-mission.md) | **Живой** план следующей миссии: волны A–E, каждый пункт раскрывается до строки одного из бэклогов и дальше до дека с числами. |
| [`plan/backlog-01-solver.md`](plan/backlog-01-solver.md) | Открытое по зоне решателя: 3 blocker, 5 major, 7 minor (проверено 2026-09-29). |
| [`plan/backlog-02-netlist.md`](plan/backlog-02-netlist.md) | Открытое по зоне netlist (31 строка открытых + 12 новых при перепроверке). |
| [`plan/backlog-03-kicad.md`](plan/backlog-03-kicad.md) | Открытое по зоне KiCAD/PCB (22 строки открытых + 12 новых при перепроверке). |
| [`plan/backlog-04-cli-ui.md`](plan/backlog-04-cli-ui.md) | Открытое по зоне CLI/UI/measure (34 строки открытых + 20 новых при перепроверке). |
| [`plan/backlog-05-tests.md`](plan/backlog-05-tests.md) | Долг по проверяемости: покрытие-мутации по файлам, вакуумные тесты, приоритеты. |
| [`plan/wave-a/netlist.md`](plan/wave-a/netlist.md) … [`measure.md`](plan/wave-a/measure.md) | Отчёты реализации волны A по шести зонам: что именно изменено, чем закрыто, что осталось за волной. |
| [`plan/backlog-06-docs.md`](plan/backlog-06-docs.md) | Оставшиеся расхождения документов, хрупкие утверждения, регламент поддержания правды. |

## Reference research (`reference-research/`)

Study of LTspice / Micro-Cap / Multisim / Proteus used to prioritise the roadmap.
Numbers here are the quantitative justification for the roadmap items in
`STATUS.md`; start at [`reference-research/INDEX.md`](reference-research/INDEX.md).

**These are 2026-09-24 measurements of foreign reference corpora.** They describe
the archives as they were that day, not this project's code, and they have not
been re-run: the Micro-Cap corpus on this disk today holds 519 `.cir`, not the 632
quoted below, and the LTspice `.asc` corpus is not on this machine at all. Treat
every corpus number in this folder as **historical**, and re-measure before
quoting it in a living document.

| File | Subject |
|------|---------|
| [`reference-research/INDEX.md`](reference-research/INDEX.md) | Master plan and prioritised roadmap (**historical snapshot, 2026-09-24**, banner present). |
| [`reference-research/ltspice.md`](reference-research/ltspice.md) | LTspice IV/17/26: formats, dialect, model cards, corpus statistics (2026-09-24). |
| [`reference-research/micro-cap.md`](reference-research/micro-cap.md) | Micro-Cap 9/11: `.cir`/`.lib` containers, the 632-file corpus and its measured limits (2026-09-24). |
| [`reference-research/multisim.md`](reference-research/multisim.md) | Multisim 10/11: interchange formats, subcircuit library (2026-09-24). |
| [`reference-research/proteus.md`](reference-research/proteus.md) | Proteus 8.x: `.asc` schematics, model import (2026-09-24). |
| [`reference-research/corpus-gap-analysis.md`](reference-research/corpus-gap-analysis.md) | What the reference corpora do *not* contain, measured (2026-09-24). |
| [`reference-research/hierarchy-review.md`](reference-research/hierarchy-review.md) | Independent review of the hierarchy loader (**snapshot 2026-09-24**, banner present; 3 blockers, 17 majors, 1 minor; blockers/majors closed 2026-09-24–25). |

## Global audit (`global-audit/`)

Six independent audits (solver, import/parity, netlist/expr/measure, CLI/UI,
tests/docs hygiene, numeric oracle), the fix logs that followed, a verification
pass, and an independent numerical re-check of the device models.

Files with a **"Historical snapshot"** banner describe the code of 2026-09-24/25
and must not be "corrected" to match today: they are the evidence that those
blockers were found *before* they were fixed. Banner status verified 2026-09-29:
present in `solver-numerics`, `import-parity`, `netlist-expr-measure`, `cli-ui`,
`tests-docs-hygiene`, `numeric-oracle` and `fix-verification`; the fix logs,
`device-verification` and `cleanup-2026-09-25` carry a date but describe the
state they were written against and are likewise not living documents.

| File | Kind |
|------|------|
| [`global-audit/solver-numerics.md`](global-audit/solver-numerics.md) | Original audit: solver/MNA numerics (historical snapshot, 2026-09-24). |
| [`global-audit/import-parity.md`](global-audit/import-parity.md) | Original audit: KiCAD import and board parity (snapshot). |
| [`global-audit/netlist-expr-measure.md`](global-audit/netlist-expr-measure.md) | Original audit: netlist, expressions, measurements (snapshot). |
| [`global-audit/cli-ui.md`](global-audit/cli-ui.md) | Original audit: CLI and desktop UI contracts (snapshot). |
| [`global-audit/tests-docs-hygiene.md`](global-audit/tests-docs-hygiene.md) | Original audit: test and documentation hygiene (snapshot). |
| [`global-audit/numeric-oracle.md`](global-audit/numeric-oracle.md) | Original audit: independent numeric oracle (snapshot). |
| [`global-audit/cli-ui-fixes.md`](global-audit/cli-ui-fixes.md) | Fix log for the CLI/UI audit. |
| [`global-audit/expr-unit-fixes.md`](global-audit/expr-unit-fixes.md) | Fix log for expressions, units and complex numbers. |
| [`global-audit/import-parity-fixes.md`](global-audit/import-parity-fixes.md) | Fix log for import/parity. |
| [`global-audit/kicad-mosfet-fixes.md`](global-audit/kicad-mosfet-fixes.md) | Fix log for KiCAD transistor recognition. |
| [`global-audit/measure-fixes.md`](global-audit/measure-fixes.md) | Fix log for measurements and result reports. |
| [`global-audit/fix-verification.md`](global-audit/fix-verification.md) | Independent check of those fixes (snapshot: 2026-09-25 morning). |
| [`global-audit/device-verification.md`](global-audit/device-verification.md) | Independent numerical re-check of the BJT/MOSFET models (2026-09-25 night). |
| [`global-audit/cleanup-2026-09-25.md`](global-audit/cleanup-2026-09-25.md) | Repository hygiene pass: what was removed, what was kept, and one recorded incident. |

## Conventions

* A report that states current behaviour must be re-verified before it is
  believed; a report with a snapshot banner is evidence, not documentation.
* Test counts live in `README.md`, `STATUS.md` and `PROJECT_STATE.md`, and they
  move together. But a **hard-coded total is only true for the minute it was
  measured**: the tree was being edited by several agents during the 2026-09-29
  audit and the count went 255 → 267 → 282 in 25 minutes. So a count in a living
  document must carry the **timestamp of the run** and the one-liner that
  re-derives it:

  ```bash
  cargo test --workspace 2>&1 | rg -o '^test result: ok\. [0-9]+ passed' \
    | rg -o '[0-9]+' | paste -sd+ - | bc
  ```

  `CHANGELOG.md` keeps per-entry historical counts and is exempt — rewriting a
  dated entry to match today would destroy the only record of what was true.
* There is exactly **one** numbered roadmap. Anything that looks like a second
  list must point at `STATUS.md` §Roadmap.
* A number that cannot be re-measured from this tree is written as
  "not verified" rather than dropped — see `audit/06-docs-truth.md` for the
  standing list.
