# Стратегии и каталог `strategies.json`

В SuZapret стратегии хранятся в привычном формате `.bat`-файлов (совместимом с [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube) и кастомными стратегиями для Linux), но **не запускаются через Windows `cmd.exe`**. Вместо этого встроенный парсер на Rust разбирает `.bat`-файл и передаёт очищенные параметры напрямую в `winws2.exe` (Windows) или в `nfqws2` + `nftables`/`iptables` (Linux).

---

## Поддерживаемые движки

| Движок | Бинарник (Windows / Linux) | Особенности |
| --- | --- | --- |
| **zapret2** (основной) | `winws2.exe` / `nfqws2` | Актуальные стратегии Flowseal v2, Lua-скрипты (`assets/lua/`), поддержка `YouTube WS` |
| **zapret v1** (совместимость) | `winws.exe` / `nfqws` | Обратная совместимость со старыми и кастомными стратегиями (например, `minecraft_hypixel_etc.bat`) |

Парсер автоматически определяет нужный движок по содержимому `.bat`-файла.

---

## Файл `assets/strategies.json`

Файл `assets/strategies.json` связывает оригинальные имена `.bat`-файлов с понятными названиями и метаданными для GUI и CLI.

Пример одной записи:

```json
{
  "id": "alt-1",
  "file": "general (ALT).bat",
  "name": "Альтернативная #1 (FakedSplit + TS)",
  "short_name": "ALT 1",
  "description": "Комбинация fake + fakedsplit со смещением TCP Timestamp (tcp_ts).",
  "engine": "zapret2",
  "source": "flowseal",
  "category": "alt",
  "tags": ["recommended", "fakedsplit", "tcp_ts"],
  "recommended": true,
  "order": 2,
  "supports_game_filter": true,
  "supports_youtube_ws": true,
  "autotune_enabled": true
}
```

### Основные поля

- `id` — короткий уникальный идентификатор для CLI (например, `suzapret start -s alt-1`).
- `file` — точное имя оригинального `.bat`-файла в папке `assets/strategies/`.
- `name` / `short_name` — красивое название для интерфейса и таблиц.
- `description` — пояснение, какой метод обхода использует стратегия.
- `engine` — `zapret2` или `zapret1`.
- `order` — порядок сортировки в списке и очередь проверки при автоподборе.
- `autotune_enabled` — участвует ли стратегия в автоматическом подборе (`false` для узкоспециализированных игровых профилей).

---

## Как добавить свою стратегию

1. Скопируйте свой `.bat`-файл в папку пользовательских стратегий (её путь можно узнать через `suzapret config show` → папка `custom-strategies`) или в `assets/strategies/`.
2. SuZapret **автоматически найдёт** новый файл при следующем запуске, определит движок (`v2` или `v1`) и добавит его в список.
3. При желании задайте ему красивое название и описание в GUI (кнопка редактирования на карточке стратегии) или командой:
   ```bash
   suzapret strategies rename my_custom.bat --name "Моя стратегия" --description "Подобрана вручную"
   ```

---

## Пользовательские списки доменов и IP

Чтобы добавить свой сайт в обход или, наоборот, исключить его из обработки, редактируйте файлы `*-user.txt` (через вкладку **«Списки и фейки»** в GUI или в текстовом редакторе):

- `list-general-user.txt` — дополнительные домены для обхода (по одному на строку, поддомены учитываются автоматически).
- `list-exclude-user.txt` — домены-исключения, которые не нужно трогать.
- `ipset-exclude-user.txt` — IP-адреса и подсети (CIDR), которые нужно исключить.

Эти файлы сохраняются и не перезаписываются при обновлении стратегий командой `suzapret update assets`.
