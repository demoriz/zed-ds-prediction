# zed-ds-prediction

[Русская версия](README.md)

A tiny local proxy between [Zed](https://zed.dev) and the DeepSeek FIM Completion API.

With the `open_ai_compatible_api` provider, Zed formats the prompt for the selected
`prompt_format`. The recommended format is `sweep`: Zed adds context from recent actions
(recent edits) to the prompt, which makes predictions more accurate, and sends `prompt`
and `suffix` as separate fields — exactly what DeepSeek expects. The proxy forwards them
to `/beta/completions` and returns the response in the OpenAI text completion format
unchanged.

If `deepseek_coder` is selected, Zed sends the prompt with FIM markup:

```
<｜fim▁begin｜>prefix<｜fim▁hole｜>suffix<｜fim▁end｜>
```

The proxy unpacks that markup back into `prefix`/`suffix` and forwards it to
`/beta/completions` as well.

## Stop tokens

Zed sends stop tokens matching the selected `prompt_format`: `<|file_sep|>` and `</s>`
for `sweep`, FIM markers for `deepseek_coder`. The proxy passes them to DeepSeek
unchanged and, as a safety net, appends `<｜fim▁end｜>` if the client did not include it.

## Environment variables

| Variable           | Required | Default                         | Purpose                                  |
| ------------------ | -------- | ------------------------------- | ---------------------------------------- |
| `DEEPSEEK_API_KEY` | yes      | —                               | DeepSeek API key                         |
| `ZDP_MODEL`        | no       | `deepseek-flash`                | Model the proxy sends to DeepSeek        |
| `ZDP_BASE_URL`     | no       | `https://api.deepseek.com/beta` | Base URL of the FIM API                  |
| `ZDP_BIND_ADDR`    | no       | `127.0.0.1:8080`                | Address the proxy listens on             |
| `ZDP_LOG`          | no       | `zed_ds_prediction=info`        | Log level                                |

Logs go to `stderr`. By default only the startup line is printed — per-request records
are available at the `debug` level (they include the prompt kind — `deepseek_fim`,
`sweep`, or `plain` — the stop tokens, and prefix/suffix sizes):

```sh
# verbose per-request FIM logging
ZDP_LOG=zed_ds_prediction=debug cargo run --release

# disable logging entirely
ZDP_LOG=off cargo run --release
```

Check the DeepSeek docs for the current model names; override `ZDP_MODEL` if needed.

## Running

```sh
export DEEPSEEK_API_KEY="sk-..."
cargo run --release
```

Health check:

```sh
curl http://127.0.0.1:8080/health
# ok
```

## Configuring Zed

In `settings.json`:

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

`prompt_format` must be `sweep` — in this format Zed adds context from recent actions
(recent edits) to the prompt, which makes predictions more accurate, and sends `prompt`
and `suffix` as separate fields.

If Zed asks for an API key for this provider, you can enter anything: the proxy does not
check incoming authorization, and the DeepSeek key is taken from the environment.

## Endpoints

- `POST /v1/completions` (and `POST /completions`) — the main FIM endpoint.
- `GET /health` (and `GET /`) — liveness check.

## Tests

```sh
cargo test
```
