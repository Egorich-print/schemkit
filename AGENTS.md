# AGENTS.md — schemkit

> Карточка собрана 2026-12-01 из README/STATUS/docs, а не по памяти. Проверяй факты файлом;
> при расхождении прав файл, а не карточку.

## Что это

SPICE-подобный симулятор схем на Rust: импорт KiCAD, CLI с JSON для агентов, десктопный UI; сверка схемы с платой (parity).

## Состояние

Active на 2026-09-29: 600 тестов, parity OK на реальной плате Polivoks-Next-V4 (167 компонентов, 61 нет), сверка с kicad-cli; README правился 2026-11-10.

- Стек: rust
- Git: — · ветка `—` · последний коммит —

## С чего начать

1. `README.md`
2. `docs/PROJECT_STATE.md`
3. `docs/INDEX.md`

## Команды

```bash
cargo build --release
cargo test --workspace
cargo run -p schemkit-ui -- <board.kicad_sch>
```

## Где что лежит

| Путь | Что это |
|---|---|
| `crates/` | исходники (Rust-крейты) |
| `demos/` | каталог (13 объектов) |
| `docs/` | документация (карта: docs/INDEX.md) |
| `target/` | артефакты сборки (не в git) |

## Документация

docs/INDEX.md — карта; docs/PROJECT_STATE.md — что движок умеет; STATUS.md — единственный нумерованный roadmap; CHANGELOG.md — даты.

- `docs/INDEX.md` — карта всех документов проекта
- `docs/history/` — журналы сессий и handoff (растёт, здесь не дублируется)
- Vault: `~/Documents/Obsidian Vault/Projects/schemkit/`

## Правила

- Секретов в репозитории нет: ключи — вне рабочего дерева (0600).
- Не выдумывать числа и статусы: указывать файл-источник.
- Push только после подтверждения владельца; коммиты — по факту работы.
- Журналы и длинные разборы — в `docs/history/`, не в корень и не сюда.

## Известные проблемы

git-репозитория нет (нет истории и диффов); AGENTS.md отсутствует; target/ 1,5 ГБ; .DS_Store; STATUS 2026-09-29 против README 2026-11-10.
