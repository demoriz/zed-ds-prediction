# zed-ds-prediction

Маленький локальный прокси между [Zed](https://zed.dev) и FIM Completion API DeepSeek.

Zed с провайдером `open_ai_compatible_api` отправляет FIM-промпт уже размеченным под
выбранный `prompt_format`. Для DeepSeek это:

```
<｜fim▁begin｜>prefix<｜fim▁hole｜>suffix<｜fim▁end｜>
```

DeepSeek же ждёт `prompt` и `suffix` отдельными полями. Прокси распаковывает промпт
Zed обратно на `prefix`/`suffix`, отправляет их в `/beta/completions` и возвращает
ответ в формате OpenAI text completion без изменений.

## Переменные окружения

| Переменная          | Обязательна | По умолчанию                      | Назначение                                   |
| ------------------- | ----------- | --------------------------------- | -------------------------------------------- |
| `DEEPSEEK_API_KEY`  | да          | —                                 | Ключ DeepSeek                                |
| `DEEPSEEK_MODEL`    | нет         | `deepseek-flash`                  | Модель, которую прокси передаёт в DeepSeek   |
| `DEEPSEEK_BASE_URL` | нет         | `https://api.deepseek.com/beta`   | Базовый URL FIM API                          |
| `BIND_ADDR`         | нет         | `127.0.0.1:8080`                  | Адрес, который слушает прокси                |
| `RUST_LOG`          | нет         | `zed_ds_prediction=info`          | Уровень логирования                          |

Логи пишутся в `stderr`. По умолчанию выводится только строка о запуске —
per-request записи доступны на уровне `debug`:

```sh
# подробный лог каждого FIM-запроса
RUST_LOG=zed_ds_prediction=debug cargo run --release

# полностью отключить логи
RUST_LOG=off cargo run --release
```

Актуальные имена моделей смотрите в документации DeepSeek; при необходимости
переопределите `DEEPSEEK_MODEL`.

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
      "prompt_format": "deepseek_coder",
      "max_output_tokens": 512
    }
  }
}
```

`prompt_format` должен быть именно `deepseek_coder` — по нему прокси понимает, как
разделить промпт на prefix и suffix.

Если Zed попросит API-ключ для этого провайдера, можно ввести любое значение:
прокси не проверяет входящую авторизацию, ключ DeepSeek берётся из окружения.

## Эндпоинты

- `POST /v1/completions` (и `POST /completions`) — основной FIM-эндпоинт.
- `GET /health` (и `GET /`) — проверка живости.

## Тесты

```sh
cargo test
```
