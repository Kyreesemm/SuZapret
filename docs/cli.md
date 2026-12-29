# Справочник команд CLI (`suzapret`)

Консольная версия **SuZapret** позволяет управлять обходом, фоновым ядром, подбором стратегий, списками и автозапуском полностью без графического окна.

> [!TIP]
> Любую команду можно запустить с флагом `--json`, чтобы получить ответ в формате JSON — удобно для скриптов и автоматизации.  
> Например: `suzapret status --json`

---

## Содержание

- [Быстрые команды на каждый день](#быстрые-команды-на-каждый-день)
- [Управление фоновым ядром (`daemon`)](#управление-фоновым-ядром-daemon)
- [Запуск, остановка и статус (`start`, `stop`, `status`)](#запуск-остановка-и-статус)
- [Трей и окно (`tray`, `gui`)](#трей-и-окно)
- [Автоподбор стратегий (`autotune`)](#автоподбор-стратегий-autotune)
- [Стратегии и `strategies.json` (`strategies`)](#стратегии-и-strategiesjson)
- [Обновление ядра и стратегий (`update`)](#обновление-ядра-и-стратегий-update)
- [Списки доменов, IPSet и фейки (`lists`)](#списки-доменов-ipset-и-фейки-lists)
- [Настройки (`config`)](#настройки-config)
- [Автозапуск / системный сервис (`service`)](#автозапуск--системный-сервис-service)
- [Диагностика и логи (`doctor`, `logs`)](#диагностика-и-логи)

---

## Быстрые команды на каждый день

```bash
# 1. Скачать официальное ядро zapret2 (делается один раз)
suzapret update binaries

# 2. Автоматически найти рабочую стратегию и сразу её включить
suzapret autotune --apply

# 3. Проверить, работает ли обход сейчас
suzapret status

# 4. Остановить обход и очистить правила сети
suzapret stop
```

На **Windows** вместо `suzapret` пишите `.\suzapret.exe` в PowerShell или `cmd`.

---

## Управление фоновым ядром (`daemon`)

SuZapret работает через фоновый демон ядра (`suzapret daemon`). Если запустить его с правами администратора/root **один раз**, все последующие команды (`start`, `stop`, `autotune`, переключение стратегий из GUI и трея) будут выполняться **без повторных запросов пароля**.

```bash
suzapret daemon --elevate   # Запустить фоновое ядро с правами root / Администратора (1 запрос пароля)
suzapret daemon --status    # Проверить, запущен ли демон, его PID и уровень прав
suzapret daemon --stop      # Остановить демон (автоматически остановит и активный обход)
```

Дополнительные флаги (обычно используются системным сервисом):

| Флаг | Описание |
| --- | --- |
| `--autostart` | Сразу включить активную стратегию при старте демона |
| `--config-dir <путь>` | Явно указать папку конфигурации |
| `--data-dir <путь>` | Явно указать папку данных (`bin`, `logs`, `user-lists`) |
| `--assets-dir <путь>` | Явно указать папку `assets` со стратегиями |

---

## Запуск, остановка и статус

### `suzapret status`
Показывает состояние фонового демона, активной стратегии, PID процесса, используемого файрвола (`nftables` / `iptables` / `WinDivert`), открытых портов и системного сервиса.

```bash
suzapret status
suzapret status --json
```

### `suzapret start`
Запускает обход DPI по активной или указанной стратегии.

```bash
suzapret start                          # Запустить активную стратегию из конфига
suzapret start -s general               # Запустить конкретную стратегию (по ID или имени .bat)
suzapret start -s alt-1 --save          # Запустить и запомнить её как стратегию по умолчанию
suzapret start -s general --dry-run     # Только показать разобранные аргументы и порты, не запуская
```

| Флаг | Описание |
| --- | --- |
| `-s, --strategy <имя>` | ID из `strategies.json` (например `alt-1`) или оригинальное имя файла (`"general (ALT).bat"`) |
| `--save` | Сохранить выбранную стратегию в конфиг как активную |
| `--dry-run` | Разобрать `.bat` и вывести итоговую команду запуска без реального старта |

### `suzapret stop`
Останавливает процесс `nfqws2`/`winws2` и полностью очищает правила файрвола (Linux) или службу драйвера `WinDivert` (Windows).

```bash
suzapret stop
```

---

## Трей и окно

SuZapret состоит из двух программ: лёгкого ядра/трея (`suzapret`) и отдельного окна интерфейса (`suzapret-gui`). Когда окно закрыто в трей, процесс `suzapret-gui` полностью выгружается и не занимает ОЗУ.

```bash
suzapret tray               # Запустить только лёгкую иконку в системном трее
suzapret tray --open-gui    # Запустить трей и сразу открыть окно интерфейса
suzapret gui                # Открыть окно интерфейса (suzapret-gui)
```

---

## Автоподбор стратегий (`autotune`)

Поочерёдно включает стратегии, проверяет доступность сайтов из `assets/targets.txt` (Discord, YouTube, Google, Cloudflare) или ваших собственных адресов, замеряет задержку и выводит рейтинг лучших стратегий.

```bash
# Проверить все подходящие стратегии, выбрать и сразу включить лучшую
suzapret autotune --apply

# Остановиться сразу, как найдётся стратегия со 100% успешностью
suzapret autotune --stop-first --apply

# Проверить только свои сайты
suzapret autotune --urls https://www.youtube.com,https://discord.com --apply

# Проверить только выбранные стратегии
suzapret autotune --strategies general,alt-1,alt-11,fake-tls-auto
```

| Флаг | По умолчанию | Описание |
| --- | --- | --- |
| `--strategies <список>` | все из каталога | Список ID стратегий через запятую |
| `--urls <список>` | из `targets.txt` | Пользовательские домены/URL через запятую |
| `--stop-first` | выкл | Остановить перебор при первом 100% результате |
| `--apply` | выкл | Сохранить лучшую стратегию в конфиг и сразу запустить её |
| `--timeout-ms <число>` | `4000` | Таймаут проверки одного адреса (в миллисекундах) |

> [!NOTE]
> Перед запуском автоподбора отключите VPN и другие программы обхода DPI, чтобы результаты проверки были точными.

---

## Стратегии и `strategies.json`

### `suzapret strategies list`
Выводит список всех доступных стратегий с понятными названиями, тегами и типом движка (`v2` или `v1`).

```bash
suzapret strategies list
suzapret strategies list --engine v2
suzapret strategies list --engine v1
```

### `suzapret strategies inspect <стратегия>`
Показывает, как встроенный парсер разобрал `.bat`-файл: какие порты TCP/UDP извлечены, какие Lua-скрипты и списки подключены, и какие итоговые аргументы передадутся движку.

```bash
suzapret strategies inspect general
suzapret strategies inspect "general (ALT).bat" --platform windows
suzapret strategies inspect general --platform linux
```

### `suzapret strategies rename <стратегия>`
Меняет отображаемое название, короткое имя или описание стратегии прямо в `assets/strategies.json`.

```bash
suzapret strategies rename alt-1 --name "Моя основная" --short "Main" --description "Стабильно работает на Ростелекоме"
```

---

## Обновление ядра и стратегий (`update`)

Бинарники ядра (`nfqws2` на Linux и `winws2.exe` + `WinDivert` на Windows) скачиваются напрямую из официальных релизов и проверяются по контрольной сумме SHA-256.

```bash
# Скачать основное ядро zapret2 (рекомендуется)
suzapret update binaries

# Скачать ядро zapret v1 (нужно только для старых/кастомных v1 стратегий)
suzapret update binaries --engine v1

# Скачать конкретную версию ядра по тегу
suzapret update binaries --engine v1 --version v72.9

# Обновить стратегии, Lua-скрипты, .bin-фейки и базовые списки из Flowseal
# (пользовательские списки *-user.txt при этом не затрагиваются)
suzapret update assets
```

---

## Списки доменов, IPSet и фейки (`lists`)

```bash
# Показать все списки доменов/IP и количество записей в них
suzapret lists show

# Переключить режим фильтрации по IP (IPSet Filter):
suzapret lists ipset loaded   # Обходить только IP из списка ipset-all.txt
suzapret lists ipset any      # Пропускать через обход любые IP (если не работает игра/сервис)
suzapret lists ipset none     # Отключить IPSet, работать только по спискам доменов

# Посмотреть доступные .bin-фейки и узнать, какие сейчас активны
suzapret lists fakes

# Заменить активный UDP-фейк для голосового чата Discord или для игр (GameFilter)
suzapret lists set-fake discord quic_initial_www_google_com.bin
suzapret lists set-fake game stun2.bin
```

---

## Настройки (`config`)

```bash
# Показать текущую конфигурацию и все рабочие папки
suzapret config show

# Изменить параметры
suzapret config set --strategy alt-11
suzapret config set --game-filter all             # disabled | all | tcp | udp
suzapret config set --game-tcp-range 1024-65535
suzapret config set --game-udp-range 1024-65535
suzapret config set --youtube-ws ws-disorder      # disabled | ws-fake | ws-disorder | ws-disorder2

# Параметры только для Linux:
suzapret config set --interface any               # Имя сетевого интерфейса (например eth0, wlan0) или any
suzapret config set --firewall auto               # auto | nftables | iptables
```

> [!IMPORTANT]
> После изменения `GameFilter`, `YouTube WS` или сетевых параметров перезапустите обход (`suzapret start`), чтобы новые настройки вступили в силу.

---

## Автозапуск / системный сервис (`service`)

Устанавливает фоновую службу в ОС (`systemd` на Linux или службу Windows `SuZapret` на Windows), чтобы обход включался автоматически вместе с компьютером.

```bash
suzapret service install   # Установить и запустить системную службу
suzapret service status    # Проверить статус службы
suzapret service remove    # Остановить и удалить службу
```

---

## Диагностика и логи

### `suzapret doctor`
Проверяет, всё ли готово к работе: наличие ассетов и бинарников ядра, права доступа, доступность файрвола (`nftables`/`iptables` или драйвера `WinDivert`), системные прокси и конфликтующие программы (например, AdGuard или другие DPI-утилиты).

```bash
suzapret doctor
```

### `suzapret logs`
Выводит последние строки лога ядра `nfqws2` / `winws2`.

```bash
suzapret logs          # Последние 50 строк
suzapret logs -n 200   # Последние 200 строк
```
