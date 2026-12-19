<p align="center">
  <img src="assets/yarust.svg" width="100%" alt="YaRust для Windows x64">
</p>

<h1 align="center">Перенос Яндекс Браузера на Rust</h1>
<p align="center">
  <a href="https://github.com/versh72/yarust-browser/actions/workflows/windows.yml"><img alt="Проверки Windows x64" src="https://github.com/versh72/yarust-browser/actions/workflows/windows.yml/badge.svg"></a>
  <img alt="Целевая версия 26.11.2.1267" src="https://img.shields.io/badge/Яндекс-26.11.2.1267-ff985e">
  <img alt="Независимый проект" src="https://img.shields.io/badge/статус-разработка-425673">
</p>
<p align="center">
  <a href="#start">Запуск</a> · <a href="#coverage">Что работает</a> · <a href="rust-port/README.md">Разбор кода</a> · <a href="#updates">Обновления</a>
</p>

YaRust — независимый проект для Windows x64. Мы переносим отдельные компоненты Яндекс Браузера 26.11.2.1267 на Rust и проверяем их на файлах исходной версии. Проект не связан с Яндексом.

> [!IMPORTANT]
> **Сейчас можно запустить страницу «О версии».** Окно читает оригинальные ресурсы с диска и показывает сведения о версии. Открывать сайты пока нельзя. Готового браузера и установщика в Releases ещё нет.

<a id="start"></a>
## Как запустить страницу «О версии»

1. Откройте [сборки Windows x64](https://github.com/versh72/yarust-browser/actions/workflows/windows.yml), выберите успешный запуск ветки `main` и скачайте **yarust-version-Windows-x64** в разделе **Artifacts**. Для скачивания нужен вход в GitHub.
2. Распакуйте архив. Программа ищет на компьютере каталоги версий `26.11.2.1267` и `26.11.3.960` с файлами `resources.pak` и `Locales\ru.pak`. Файлы Яндекса в архив не входят.
3. Запустите `yarust-version.exe`. Измените ширину окна, прокрутите таблицу колёсиком мыши или скопируйте номер версии кнопкой вверху.

<details>
<summary>Выбор каталога вручную и сборка из исходников</summary>

В PowerShell укажите каталог с номером версии. Для уже распакованного файла выполните

```powershell
$env:YANDEX_COMPAT_DIR = 'C:\Program Files\Yandex\YandexBrowser\Application\26.11.3.960'
.\yarust-version.exe
```

Для сборки из корня репозитория понадобится Rust MSVC для Windows x64.

```powershell
cargo run --release --locked --manifest-path rust-port/Cargo.toml --example yarust-version
```

Добавьте `-- --check` в конец команды Cargo, чтобы проверить отрисовку при ширине 480 и 1024 пикселя в скрытом окне. При успехе программа вернёт код 0.

</details>

<a id="coverage"></a>
## Что работает

| Компонент | Что проверили |
| --- | --- |
| [Запуск](rust-port/main_delegate.rs) | Разбор аргументов Windows, подготовку данных запуска и обработку кодов возврата |
| [Ресурсы](rust-port/pak.rs) | Чтение пакетов, локализацию и поиск встроенных страниц по пути |
| [JavaScript](rust-port/v8_generator.rs) | Арифметику, условия, циклы, 22 функции из пакетов и сравнение результатов с V8 в Node.js |
| [Страница версии](rust-port/webui_document.rs) | HTML через `scraper` и `html5ever`, часть CSS таблицы, два обработчика изменения текста из `about_version.js` |
| [Окно Windows](rust-port/examples/yarust-version.rs) | Вывод через GDI, перенос текста, прокрутку и кнопку копирования |

Для просмотра сайтов ещё нужны загрузка и навигация, полноценная вёрстка, DOM с событиями и исполнение скриптов страниц. Цель по памяти составляет около **50 МБ**. Расход памяти всего браузера пока не измерен.

## Проверки

В корне репозитория на Windows x64 с Rust MSVC и Node.js выполните

```powershell
cargo test --locked --release --manifest-path rust-port/Cargo.toml
cargo test --locked --release --manifest-path rust-port/updates/Cargo.toml
node --test tools/upstream.test.mjs
```

Эти команды не требуют файлов оригинального браузера. Дополнительные локальные проверки описаны в [инструкции](rust-port/README.md). Листинги и файлы Яндекса сюда не входят.

<a id="updates"></a>
## Обновления

### Новая версия Яндекса

[Проверка каталога WinGet](.github/workflows/upstream.yml) запускается дважды в сутки. При появлении версии Yandex.Browser выше 26.11.3.960 она создаёт одну задачу на последнюю найденную версию. Закрытые задачи учитываются. Каталог может обновляться с задержкой. Скрипт не получает исходники Яндекса. Изменения нужно перенести и проверить отдельно.

### Выпуск YaRust

[Сборка Windows](.github/workflows/windows.yml) проверяет код. Когда в пакете `yandex-browser-port` появится исполняемая цель `yarust-browser`, успешная проверка новой версии `x.y.z` в основной ветке позволит автоматически выпустить `yarust-browser.exe` с тегом `vx.y.z`. До добавления цели шаг публикации пропускается. Номер этого пакета независим от версии Яндекса.

[Клиент обновлений](rust-port/updates/lib.rs) рассчитан на однофайловую переносимую сборку. Для интеграции приложению нужно вызвать `yarust_update::check(env!("CARGO_PKG_VERSION"))` в фоновом потоке, сохранить сессию и передать предложение в `Offer::prompt_and_install`. Модуль показывает системное окно подтверждения. После согласия он проверяет URL, размер, SHA-256 по данным [GitHub Releases](https://docs.github.com/en/rest/releases/releases) и заголовок Windows x64. Отдельной подписи издателя нет. Доверие зависит от GitHub и прав на выпуск в этом репозитории. Предыдущий файл сохраняется как `yarust-browser.exe.previous`. После успешной замены приложение должно штатно завершить работу. Обновление действует при следующем запуске. Интеграции с окном браузера и перезапуска пока нет.

Проверить наличие обновления без установки можно командой

```powershell
cargo run --locked --release --manifest-path rust-port/updates/Cargo.toml --example check -- 0.1.0
```
