# zed-ds-prediction

[English version](README_en.md)

Маленький локальный прокси между [Zed](https://zed.dev) и FIM Completion API DeepSeek.

Zed с провайдером `open_ai_compatible_api` форматирует промпт под выбранный
`prompt_format`. Рекомендуемый формат — `sweep`: в нём Zed добавляет в промпт
контекст последних действий (недавние правки), поэтому предсказания точнее, а
`prompt` и `suffix` приходят отдельными полями — ровно так, как их ждёт DeepSeek.
Прокси передаёт их в `/beta/completions` и возвращает ответ в формате OpenAI text
completion без изменений.

Если выбран `deepseek_coder`, Zed присылает промпт с FIM-разметкой:

```
<｜fim▁begin｜>prefix<｜fim▁hole｜>suffix<｜fim▁end｜>
```

Прокси распаковывает такую разметку обратно на `prefix`/`suffix` и тоже
отправляет в `/beta/completions`.

## Стоп-токены

Zed присылает стоп-токены под выбранный `prompt_format`: для `sweep` — `<|file_sep|>`
и `</s>`, для `deepseek_coder` — FIM-маркеры. Прокси передаёт их в DeepSeek без
изменений и на всякий случай добавляет `<｜fim▁end｜>`, если клиент его не указал.

## Переменные окружения

| Переменная         | Обязательна | По умолчанию                    | Назначение                                 |
| ------------------ | ----------- | ------------------------------- | ------------------------------------------ |
| `DEEPSEEK_API_KEY` | да          | —                               | Ключ DeepSeek                              |
| `ZDP_MODEL`        | нет         | `deepseek-flash`                | Модель, которую прокси передаёт в DeepSeek |
| `ZDP_BASE_URL`     | нет         | `https://api.deepseek.com/beta` | Базовый URL FIM API                        |
| `ZDP_BIND_ADDR`    | нет         | `127.0.0.1:8080`                | Адрес, который слушает прокси              |
| `ZDP_LOG`          | нет         | `zed_ds_prediction=info`        | Уровень логирования                        |

Логи пишутся в `stderr`. По умолчанию выводится только строка о запуске —
per-request записи доступны на уровне `debug` (в них есть тип промпта —
`deepseek_fim`, `sweep` или `plain`, — стоп-токены и размеры prefix/suffix):

```sh
# подробный лог каждого FIM-запроса
ZDP_LOG=zed_ds_prediction=debug cargo run --release

# полностью отключить логи
ZDP_LOG=off cargo run --release
```

Актуальные имена моделей смотрите в документации DeepSeek; при необходимости
переопределите `ZDP_MODEL`.

## Запуск

```sh
export DEEPSEEK_API_KEY="sk-..."
cargo run --release
```

Проверка:

```sh
curl http://127.0.0.1:8080/health
# ok
```

## Настройка Zed

В `settings.json`:

```json
{
  "edit_predictions": {
    "provider": "open_ai_compatible_api",
    "open_ai_compatible_api": {
      "api_url": "http://127.0.0.1:8080/v1/completions",
      "model": "deepseek-flash",
      "prompt_format": "sweep",
      "max_output_tokens": 512,
      "prediction_debounce": 150
    }
  }
}
```

`prompt_format` должен быть именно `sweep` — в этом формате Zed добавляет в промпт
контекст последних действий (недавние правки), поэтому предсказания точнее, а
`prompt` и `suffix` передаёт отдельными полями.

Если Zed попросит API-ключ для этого провайдера, можно ввести любое значение:
прокси не проверяет входящую авторизацию, ключ DeepSeek берётся из окружения.

## Эндпоинты

- `POST /v1/completions` (и `POST /completions`) — основной FIM-эндпоинт.
- `GET /health` (и `GET /`) — проверка живости.

## Тесты

```sh
cargo test
```
