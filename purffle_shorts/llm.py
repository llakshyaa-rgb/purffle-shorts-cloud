"""Pluggable LLMs: OpenAI-compatible endpoints plus native Anthropic Claude, with a fallback chain.

Pick one with LLM_PROVIDER (or --provider) and LLM_MODEL (or --model). With LLM_PROVIDER=auto the
first supported provider whose API key is present is used. LLM_FALLBACKS adds optional backups.
"""

from __future__ import annotations

import json
import logging
import os
import re
import threading
import time
from dataclasses import dataclass
from typing import Any

from .config import Settings
from .utils import PermanentError, http, raise_for_status, with_retries

log = logging.getLogger("purffle")

# Process-wide cooldowns stop parallel Studio jobs piling onto an overloaded endpoint.
_PROVIDER_COOLDOWNS: dict[str, float] = {}
_PROVIDER_ROUTE_NEXT: dict[tuple[str, ...], int] = {}
_PROVIDER_COOLDOWN_LOCK = threading.Lock()
_PROVIDER_COOLDOWN_SECONDS = 90

CLOUDFLARE_POOL = ("cloudflare_gemma", "cloudflare_glm", "cloudflare_gpt_oss", "cloudflare_llama")
TASK_PROVIDER = {
    "script": "cloudflare_gemma",
    "visual": "cloudflare_glm",
    "planning": "cloudflare_llama",
    "review": "cloudflare_gpt_oss",
    "vision": "cloudflare_llama",
}


def _provider_key(provider: Provider) -> str:
    return f"{getattr(provider, 'name', '')}:{getattr(provider, 'model', '')}"


def _is_transient_provider_error(error: BaseException) -> bool:
    message = str(error).lower()
    return any(term in message for term in (
        "http 408", "http 429", "http 502", "http 503", "http 504",
        "rate limit", "temporarily unavailable", "overloaded", "high demand",
        "timed out", "timeout", "connection error", "connection reset",
        "server disconnected",
    ))


def _cool_provider(provider: Provider, error: BaseException) -> None:
    if not _is_transient_provider_error(error):
        return
    key = _provider_key(provider)
    with _PROVIDER_COOLDOWN_LOCK:
        _PROVIDER_COOLDOWNS[key] = time.monotonic() + _PROVIDER_COOLDOWN_SECONDS
    log.warning("%s temporarily paused for %ds after a transient failure; routing work to another provider",
                provider, _PROVIDER_COOLDOWN_SECONDS)


class LLMError(RuntimeError):
    pass


class LLMConfigError(LLMError):
    """Missing key, unknown provider, etc. — stop instead of retrying every video."""


@dataclass(frozen=True)
class Preset:
    name: str
    label: str
    base_url: str
    key_envs: tuple[str, ...]
    default_model: str
    kind: str = "openai"          # openai (chat/completions compatible) | anthropic | cloudflare
    json_mode: bool = True        # supports response_format={"type":"json_object"}
    local: bool = False
    schema_mode: bool = False     # supports strict response_format={"type":"json_schema"} (exact keys and types)


PRESETS: dict[str, Preset] = {p.name: p for p in [
    Preset("openai", "OpenAI (GPT)", "https://api.openai.com/v1", ("OPENAI_API_KEY",), "gpt-4o-mini",
           schema_mode=True),
    Preset("anthropic", "Anthropic (Claude)", "", ("ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"),
           "claude-opus-5-5", kind="anthropic"),
    Preset("gemini", "Google Gemini", "https://generativelanguage.googleapis.com/v1beta/openai",
           ("GEMINI_API_KEY", "GOOGLE_API_KEY"), "gemini-2.5-flash", schema_mode=True),
    Preset("cloudflare_gemma", "Cloudflare Workers AI (Gemma 4)", "", ("CLOUDFLARE_API_TOKEN",),
           "@cf/google/gemma-4-26b-a4b-it", kind="cloudflare"),
    Preset("cloudflare_glm", "Cloudflare Workers AI (GLM-4.7 Flash)", "", ("CLOUDFLARE_API_TOKEN",),
           "@cf/zai-org/glm-4.7-flash", kind="cloudflare"),
    Preset("cloudflare_gpt_oss", "Cloudflare Workers AI (GPT-OSS 20B)", "", ("CLOUDFLARE_API_TOKEN",),
           "@cf/openai/gpt-oss-20b", kind="cloudflare"),
    Preset("cloudflare_llama", "Cloudflare Workers AI (Llama 4 Scout)", "", ("CLOUDFLARE_API_TOKEN",),
           "@cf/meta/llama-4-scout-17b-16e-instruct", kind="cloudflare"),
    Preset("groq", "Groq (Llama, fast)", "https://api.groq.com/openai/v1", ("GROQ_API_KEY",),
           "llama-3.3-70b-versatile"),
    Preset("apinex", "APInex (OpenAI-compatible free models)", "https://api.apinex.bond/v1",
           ("APINEX_API_KEY",), "free/deepseek-v4.1-flash", schema_mode=False),
    Preset("deepseek", "DeepSeek", "https://api.deepseek.com/v1", ("DEEPSEEK_API_KEY",), "deepseek-chat"),
    Preset("mistral", "Mistral", "https://api.mistral.ai/v1", ("MISTRAL_API_KEY",), "mistral-small-latest"),
    Preset("together", "Together AI", "https://api.together.xyz/v1", ("TOGETHER_API_KEY",),
           "meta-llama/Llama-3.3-70B-Instruct-Turbo", json_mode=False),
    Preset("xai", "xAI (Grok)", "https://api.x.ai/v1", ("XAI_API_KEY",), "grok-3-mini"),
    Preset("ollama", "Ollama (local, free)", "http://localhost:11434/v1", (), "llama3.1", local=True,
           schema_mode=True),
    Preset("lmstudio", "LM Studio (local, free)", "http://localhost:1234/v1", (), "local-model",
           json_mode=False, local=True, schema_mode=True),
    Preset("custom", "Any OpenAI-compatible URL (LLM_BASE_URL)", "", ("LLM_API_KEY",), ""),
]}

AUTO_ORDER = [*CLOUDFLARE_POOL, "openai", "anthropic", "gemini", "groq", "apinex", "deepseek", "mistral", "together", "xai"]

# Claude models whose requests get server-side refusal fallbacks ("default" routing) by default.
_CLAUDE_FALLBACK_MODELS = {"claude-fable-5-1", "claude-opus-5-5", "claude-opus-5", "claude-sonnet-5-5"}
# Claude Opus 5.5 thinks at "medium" effort unless asked; scripts and reviews are worth "high".
_CLAUDE_DEFAULT_EFFORT = {"claude-opus-5-5": "high"}


def _key_for(preset: Preset, settings: Settings) -> str:
    if preset.kind == "cloudflare":
        return settings.cloudflare_api_token if settings.cloudflare_account_id else ""
    if preset.name == "custom":
        return settings.llm_api_key
    for env in preset.key_envs:
        if os.getenv(env):
            return os.environ[env]
    return settings.llm_api_key if preset.name == settings.llm_provider else ""


def _ollama_up(base_url: str) -> bool:
    try:
        root = base_url.rsplit("/v1", 1)[0]
        return http().get(root + "/api/tags", timeout=1.5).ok
    except Exception:
        return False


def ollama_url() -> str:
    host = os.getenv("OLLAMA_HOST", "").rstrip("/") or PRESETS["ollama"].base_url
    if not host.startswith("http"):
        host = "http://" + host
    return host if host.endswith("/v1") else host + "/v1"


def ollama_models(base_url: str) -> list[str] | None:
    """Models pulled into Ollama, or None when Ollama is not reachable."""
    try:
        r = http().get(base_url.rsplit("/v1", 1)[0] + "/api/tags", timeout=1.5)
        return [m.get("name", "") for m in r.json().get("models", [])] if r.ok else None
    except Exception:
        return None


def ollama_has(installed: list[str], model: str) -> bool:
    return model in installed or (":" not in model and f"{model}:latest" in installed)


def available_providers(settings: Settings) -> list[str]:
    """Providers that have credentials configured (in auto order)."""
    return [n for n in AUTO_ORDER if _key_for(PRESETS[n], settings)]


def resolve_provider_name(settings: Settings) -> str:
    name = settings.llm_provider or "auto"
    if name != "auto":
        if name not in PRESETS:
            raise LLMConfigError(f"Unknown LLM_PROVIDER '{name}'. Choose one of: {', '.join(PRESETS)}")
        return name
    if settings.llm_base_url:
        return "custom"
    found = available_providers(settings)
    if found:
        return found[0]
    if _ollama_up(ollama_url()):
        return "ollama"
    raise LLMConfigError(
        "No LLM is configured. Set one API key in .env (OPENAI_API_KEY, ANTHROPIC_API_KEY, GEMINI_API_KEY, "
        "GROQ_API_KEY, APINEX_API_KEY, DEEPSEEK_API_KEY, MISTRAL_API_KEY, ...), run Ollama locally, "
        "or try the no-key demo:  python -m purffle_shorts demo"
    )




class Provider:
    name: str = ""
    model: str = ""

    def complete(self, system: str, user: str, *, schema: dict | None = None,
                 temperature: float = 0.9, max_tokens: int = 4000) -> str:
        raise NotImplementedError

    def __str__(self) -> str:
        return f"{self.name}:{self.model}"


def extract_json(text: str) -> dict[str, Any]:
    """Parse a JSON object from a model reply, including fenced or wrapped JSON."""
    t = text.strip()
    t = re.sub(r"^```(?:json)?\s*|\s*```$", "", t, flags=re.I | re.S).strip()

    # First, try parsing the complete response.
    try:
        val = json.loads(t)
        if isinstance(val, dict):
            return val
    except json.JSONDecodeError:
        pass

    # Try extracting the JSON object if the model added extra text.
    start = t.find("{")
    end = t.rfind("}")
    if start != -1 and end > start:
        chunk = t[start:end + 1]
        try:
            val = json.loads(chunk)
            if isinstance(val, dict):
                return val
        except json.JSONDecodeError:
            # Retry after removing common trailing commas.
            try:
                cleaned = re.sub(r",\s*([}\]])", r"\1", chunk)
                val = json.loads(cleaned)
                if isinstance(val, dict):
                    return val
            except json.JSONDecodeError:
                pass

    # Report the failure without dumping a potentially huge response.
    preview = t[:500]
    raise LLMError(
        f"Model returned invalid or incomplete JSON. "
        f"Response preview: {preview!r}"
    )


class OpenAICompatible(Provider):
    def __init__(self, preset: Preset, model: str, api_key: str, base_url: str):
        self.name, self.preset, self.model = preset.name, preset, model
        self.api_key, self.base_url = api_key, base_url.rstrip("/")
        self._json_mode = preset.json_mode
        self._schema_mode = preset.schema_mode and os.getenv("LLM_JSON_SCHEMA", "true").lower() not in ("0", "false")

    def _is_reasoning_model(self) -> bool:
        return bool(re.match(r"^(o\d|gpt-5)", self.model.split("/")[-1]))

    def complete(self, system, user, *, schema=None, temperature=0.9, max_tokens=4000) -> str:
        is_cloudflare = self.preset.kind == "cloudflare"
        is_responses = self.preset.name == "cloudflare_gpt_oss"
        requested = max(512, int(max_tokens))

        if is_responses:
            # GPT-OSS has a dedicated Responses endpoint on Workers AI.
            payload: dict[str, Any] = {
                "model": self.model,
                "input": [
                    {"role": "system", "content": system},
                    {"role": "user", "content": user},
                ],
                "reasoning": {"effort": "low"},
                "max_output_tokens": requested,
                "store": False,
            }
            endpoint = f"{self.base_url}/responses"
        else:
            payload = {
                "model": self.model,
                "messages": [{"role": "system", "content": system}, {"role": "user", "content": user}],
            }
            if is_cloudflare:
                payload["temperature"] = temperature
                payload["max_tokens"] = requested
                if self.preset.name in ("cloudflare_gemma", "cloudflare_glm"):
                    payload["chat_template_kwargs"] = {
                        "enable_thinking": False,
                    }
            elif self._is_reasoning_model():
                payload["max_completion_tokens"] = requested if requested <= 3000 else max(requested, 8000)
            else:
                payload["temperature"] = temperature
                payload["max_tokens"] = requested if requested <= 3000 else max(requested, 12000)
            if schema and self._schema_mode:
                payload["response_format"] = {
                    "type": "json_schema",
                    "json_schema": {"name": "reply", "schema": schema, "strict": True},
                }
            elif schema is not None and self._json_mode:
                payload["response_format"] = {"type": "json_object"}
            endpoint = f"{self.base_url}/chat/completions"

        headers = {"Content-Type": "application/json"}
        if self.api_key:
            headers["Authorization"] = f"Bearer {self.api_key}"
        try:
            timeout = 600 if self.preset.local else 120
            r = http().post(endpoint, json=payload, headers=headers, timeout=timeout)
            raise_for_status(r, f"{self}")
        except PermanentError as e:
            fmt = payload.get("response_format", {}).get("type")
            error_text = str(e).lower()
            named = any(k in error_text for k in ("response_format", "json_schema", "schema", "structured"))
            generic = fmt == "json_schema" and ("http 400" in error_text or "http 422" in error_text)
            if fmt and (named or generic):
                if fmt == "json_schema":
                    self._schema_mode = False
                    log.info("%s: no strict JSON schema support; using JSON mode", self)
                else:
                    self._json_mode = False
                return self.complete(system, user, schema=schema, temperature=temperature, max_tokens=max_tokens)
            raise

        data = r.json()
        if is_responses:
            finish_reason = data.get("status")
            if finish_reason == "incomplete" or data.get("incomplete_details"):
                raise LLMError(f"{self}: Responses API output was incomplete: {data.get('incomplete_details')}")
            content = data.get("output_text")
            if not content:
                parts = []
                for item in data.get("output") or []:
                    if not isinstance(item, dict):
                        continue
                    for part in item.get("content") or []:
                        if isinstance(part, dict) and part.get("type") in ("output_text", "text"):
                            parts.append(part.get("text") or "")
                content = "".join(parts)
        else:
            try:
                choice = data["choices"][0]
                message = choice["message"]
                content = message.get("content")
                finish_reason = choice.get("finish_reason")
            except (KeyError, IndexError, TypeError) as e:
                raise LLMError(f"{self}: unexpected response {str(data)[:300]}") from e
            if isinstance(content, list):
                content = "".join(
                    part.get("text", "") for part in content if isinstance(part, dict)
                )
        if finish_reason == "length":
            budget = payload.get("max_tokens", payload.get("max_completion_tokens", payload.get("max_output_tokens", max_tokens)))
            raise LLMError(f"{self}: output truncated by provider (finish_reason=length, requested max_tokens={budget})")
        if not isinstance(content, str) or not content.strip():
            raise LLMError(
                f"{self}: empty final answer (finish_reason={finish_reason}); "
                "reasoning-only output is not accepted as a completed response"
            )
        return content.strip()

    def complete_vision(self, system, user, images, *, schema=None, temperature=0.2, max_tokens=5000) -> str:
        """OpenAI-compatible multimodal request; images are small base64 JPEG samples."""
        content: list[dict[str, Any]] = [{"type": "text", "text": user}]
        for item in images:
            content.append({"type": "text", "text": f"Video frame at {float(item['timestamp']):.2f} seconds"})
            content.append({"type": "image_url", "image_url": {
                "url": f"data:{item.get('mime', 'image/jpeg')};base64,{item['data']}",
                "detail": "low",
            }})
        payload: dict[str, Any] = {
            "model": self.model,
            "messages": [{"role": "system", "content": system}, {"role": "user", "content": content}],
        }
        if self.preset.kind == "cloudflare" and self.preset.name in ("cloudflare_gemma", "cloudflare_glm"):
            payload["chat_template_kwargs"] = {"enable_thinking": False}
        if self._is_reasoning_model():
            payload["max_completion_tokens"] = max(512, int(max_tokens))
        else:
            payload["temperature"] = temperature
            payload["max_tokens"] = max(512, int(max_tokens))
        if schema and self._schema_mode:
            payload["response_format"] = {"type": "json_schema",
                                          "json_schema": {"name": "reply", "schema": schema, "strict": True}}
        elif schema is not None and self._json_mode:
            payload["response_format"] = {"type": "json_object"}
        headers = {"Content-Type": "application/json"}
        if self.api_key:
            headers["Authorization"] = f"Bearer {self.api_key}"
        timeout = 600 if self.preset.local else 90
        try:
            response = http().post(f"{self.base_url}/chat/completions", json=payload,
                                   headers=headers, timeout=timeout)
            raise_for_status(response, f"{self} vision")
            data = response.json()
            choice = data["choices"][0]
            message = choice["message"]
            result = message.get("content")
            if isinstance(result, list):
                result = "".join(str(part.get("text") or "") for part in result if isinstance(part, dict))
            if choice.get("finish_reason") == "length":
                raise LLMError(f"{self}: visual analysis reply was truncated")
            if not result:
                raise LLMError(f"{self}: empty visual analysis reply")
            return result
        except PermanentError as exc:
            fmt = payload.get("response_format", {}).get("type")
            message_text = str(exc).lower()
            named = any(term in message_text for term in ("response_format", "json_schema", "schema", "structured"))
            generic = fmt == "json_schema" and ("http 400" in message_text or "http 422" in message_text)
            if fmt and (named or generic):
                if fmt == "json_schema":
                    self._schema_mode = False
                else:
                    self._json_mode = False
                return self.complete_vision(system, user, images, schema=schema,
                                            temperature=temperature, max_tokens=max_tokens)
            raise
        except (KeyError, IndexError, TypeError) as exc:
            raise LLMError(f"{self}: unexpected vision response") from exc


class AnthropicProvider(Provider):
    """Native Claude via the official Anthropic SDK (structured JSON output + refusal fallbacks)."""

    def __init__(self, model: str, api_key: str, effort: str = ""):
        try:
            import anthropic
        except ImportError as e:
            raise LLMConfigError("The Anthropic provider needs the SDK:  pip install anthropic") from e
        self.name, self.model, self.effort = "anthropic", model, effort
        self._anthropic = anthropic
        # With no explicit key the SDK resolves ANTHROPIC_API_KEY / ANTHROPIC_AUTH_TOKEN / `ant auth login`.
        self.client = anthropic.Anthropic(api_key=api_key) if api_key else anthropic.Anthropic()

    def complete(self, system, user, *, schema=None, temperature=0.9, max_tokens=4000) -> str:
        a = self._anthropic
        kwargs: dict[str, Any] = {
            "model": self.model,
            "max_tokens": 16000,  # thinking is on by default on current Claude models; leave room
            "system": system,
            "messages": [{"role": "user", "content": user}],
        }
        output_config: dict[str, Any] = {}
        if schema:
            output_config["format"] = {"type": "json_schema", "schema": schema}
        effort = self.effort or _CLAUDE_DEFAULT_EFFORT.get(self.model, "")
        if effort:
            output_config["effort"] = effort
        if output_config:
            kwargs["output_config"] = output_config
        # Sampling params (temperature) are rejected by current Claude models, so none are sent.
        try:
            if self.model in _CLAUDE_FALLBACK_MODELS:
                resp = self.client.beta.messages.create(
                    betas=["server-side-fallback-2026-07-01"], fallbacks="default", **kwargs)
            else:
                resp = self.client.messages.create(**kwargs)
        except (a.BadRequestError, a.AuthenticationError, a.PermissionDeniedError, a.NotFoundError) as e:
            raise PermanentError(f"{self}: {e}") from e
        except (a.RateLimitError, a.APIStatusError, a.APIConnectionError) as e:
            raise LLMError(f"{self}: {e}") from e
        if resp.stop_reason == "refusal":
            raise PermanentError(f"{self}: request declined by the model")
        if resp.stop_reason == "max_tokens":
            raise LLMError(f"{self}: the reply was cut off at the token limit")
        text = "".join(b.text for b in resp.content if b.type == "text")
        if not text.strip():
            raise LLMError(f"{self}: empty reply (stop_reason={resp.stop_reason})")
        return text

    def complete_vision(self, system, user, images, *, schema=None, temperature=0.2, max_tokens=6000) -> str:
        """Claude vision request using the same configured Anthropic account and model."""
        a = self._anthropic
        content: list[dict[str, Any]] = [{"type": "text", "text": user}]
        for item in images:
            content.append({"type": "text", "text": f"Video frame at {float(item['timestamp']):.2f} seconds"})
            content.append({"type": "image", "source": {
                "type": "base64", "media_type": item.get("mime", "image/jpeg"), "data": item["data"]
            }})
        kwargs: dict[str, Any] = {
            "model": self.model, "max_tokens": max(16000, int(max_tokens)),
            "system": system, "messages": [{"role": "user", "content": content}],
        }
        output_config: dict[str, Any] = {}
        if schema:
            output_config["format"] = {"type": "json_schema", "schema": schema}
        effort = self.effort or _CLAUDE_DEFAULT_EFFORT.get(self.model, "")
        if effort:
            output_config["effort"] = effort
        if output_config:
            kwargs["output_config"] = output_config
        try:
            if self.model in _CLAUDE_FALLBACK_MODELS:
                resp = self.client.beta.messages.create(
                    betas=["server-side-fallback-2026-07-01"], fallbacks="default", **kwargs)
            else:
                resp = self.client.messages.create(**kwargs)
        except (a.BadRequestError, a.AuthenticationError, a.PermissionDeniedError, a.NotFoundError) as exc:
            raise PermanentError(f"{self} vision: {exc}") from exc
        except (a.RateLimitError, a.APIStatusError, a.APIConnectionError) as exc:
            raise LLMError(f"{self} vision: {exc}") from exc
        if resp.stop_reason == "refusal":
            raise PermanentError(f"{self}: visual analysis request declined")
        if resp.stop_reason == "max_tokens":
            raise LLMError(f"{self}: visual analysis reply was cut off")
        result = "".join(block.text for block in resp.content if block.type == "text")
        if not result.strip():
            raise LLMError(f"{self}: empty visual analysis reply")
        return result


def build_provider(name: str, settings: Settings, model: str = "") -> Provider:
    preset = PRESETS[name]
    chosen = model
    model = model or preset.default_model
    key = _key_for(preset, settings)
    if preset.kind == "anthropic":
        return AnthropicProvider(model, key, settings.anthropic_effort)
    base_url = preset.base_url
    if preset.kind == "cloudflare":
        if not settings.cloudflare_account_id or not key:
            raise LLMConfigError("Cloudflare Workers AI needs CLOUDFLARE_ACCOUNT_ID and CLOUDFLARE_API_TOKEN in .env")
        base_url = ("https://api.cloudflare.com/client/v4/accounts/"
                    f"{settings.cloudflare_account_id}/ai/v1")
    elif name == "custom":
        base_url = settings.llm_base_url
        if not base_url or not model:
            raise LLMConfigError("LLM_PROVIDER=custom needs LLM_BASE_URL and LLM_MODEL")
    elif name == "ollama":
        base_url = ollama_url()
        installed = None if chosen else ollama_models(base_url)
        if installed and not ollama_has(installed, model):
            # No model chosen and the default is not pulled: use one that is, instead of failing every video.
            log.info("Ollama has no '%s'; using installed model '%s' (set LLM_MODEL to choose)", model, installed[0])
            model = installed[0]
    if settings.llm_base_url and name == settings.llm_provider:
        base_url = settings.llm_base_url
    if not key and not preset.local and name != "custom":
        raise LLMConfigError(f"{preset.label}: set {' or '.join(preset.key_envs)} in .env")
    return OpenAICompatible(preset, model, key, base_url)


class LLM:
    """Primary provider + ordered fallbacks. ``complete_json`` returns a parsed dict."""

    def __init__(self, settings: Settings):
        self.settings = settings
        primary = resolve_provider_name(settings)
        # Keep explicit fallbacks, then register all four Cloudflare specialists when configured.
        names = [primary] + [n for n in settings.llm_fallbacks if n != primary and n in PRESETS]
        if settings.cloudflare_account_id and settings.cloudflare_api_token:
            names.extend(n for n in CLOUDFLARE_POOL if n not in names)
        self.providers: list[Provider] = []
        for n in names:
            try:
                self.providers.append(build_provider(n, settings, settings.llm_model if n == primary else ""))
            except LLMError as e:
                if n == primary:
                    raise
                log.warning("Skipping fallback %s: %s", n, e)

    @property
    def label(self) -> str:
        return str(self.providers[0])

    def _provider_order(self, task: str = "") -> list[Provider]:
        """Use the designated specialist first, then the remaining providers as failovers."""
        preferred = TASK_PROVIDER.get(task)
        if preferred and any(p.name == preferred for p in self.providers):
            ordered = [p for p in self.providers if p.name == preferred]
            ordered += [p for p in self.providers if p.name != preferred]
            now = time.monotonic()
            with _PROVIDER_COOLDOWN_LOCK:
                ready = [p for p in ordered if _PROVIDER_COOLDOWNS.get(_provider_key(p), 0) <= now]
                if ready:
                    return ready
                return [min(ordered, key=lambda p: _PROVIDER_COOLDOWNS.get(_provider_key(p), 0))]
        if len(self.providers) < 2:
            return list(self.providers)
        pool = tuple(_provider_key(p) for p in self.providers)
        with _PROVIDER_COOLDOWN_LOCK:
            start = _PROVIDER_ROUTE_NEXT.get(pool, 0) % len(self.providers)
            _PROVIDER_ROUTE_NEXT[pool] = (start + 1) % len(self.providers)
            rotated = self.providers[start:] + self.providers[:start]
            now = time.monotonic()
            ready = [p for p in rotated if _PROVIDER_COOLDOWNS.get(_provider_key(p), 0) <= now]
        # If all providers are cooling down, try the one nearest to recovery.
        if not ready:
            ready = [min(rotated, key=lambda p: _PROVIDER_COOLDOWNS.get(_provider_key(p), 0))]
        return ready

    def complete_vision_json(self, system: str, user: str, images: list[dict], schema: dict | None = None,
                             max_tokens: int = 5000, temperature: float = 0.2) -> dict[str, Any]:
        """Try configured multimodal providers; caller can fall back to transcript-only analysis."""
        errors = []
        for provider in self._provider_order("vision"):
            # Workers AI GPT-OSS uses the Responses API for text, not this chat-completions
            # vision route. GLM-4.7 Flash is text-only here; don't waste requests on it.
            if getattr(provider, "name", "") in ("cloudflare_gpt_oss", "cloudflare_glm"):
                continue
            method = getattr(provider, "complete_vision", None)
            if not callable(method):
                continue
            try:
                raw = method(system, user, images, schema=schema, max_tokens=max_tokens, temperature=temperature)
                return extract_json(raw)
            except Exception as exc:
                _cool_provider(provider, exc)
                errors.append(f"{provider}: {exc}")
                log.warning("Visual analysis provider %s unavailable: %s", provider, exc)
        raise LLMError("No configured provider completed visual analysis: " + "; ".join(errors or
                       ["the selected provider has no multimodal endpoint"]))

    def complete_json(self, system: str, user: str, schema: dict | None = None,
                      max_tokens: int = 4000, temperature: float | None = None,
                      task: str = "") -> dict[str, Any]:
        """``temperature`` overrides LLM_TEMPERATURE for this call (low for grading, where repeatability matters)."""
        errors = []
        temp = self.settings.llm_temperature if temperature is None else temperature
        for p in self._provider_order(task):
            def _call(p=p):
                provider_name = getattr(p, "name", "").lower()
                model_name = getattr(p, "model", "").lower()
                is_free_route = (
                    provider_name == "apinex"
                    and ("/free" in model_name or model_name.startswith("free/")
                         or model_name.endswith(":free"))
                )

                def compact_recovery(reason: Exception) -> dict[str, Any]:
                    log.warning("%s failed; attempting compact JSON recovery: %s", p, reason)

                    # Preserve the full creative brief and its natural scope. Recovery is
                    # only for response formatting/truncation: never shrink the script, force a
                    # fixed scene count, or impose arbitrary sentence/word limits.
                    compact_system = (
                        system.rstrip()
                        + "\n\nReturn one complete, valid JSON object matching the requested schema. "
                          "Preserve the full creative brief, quality, pacing, detail, and natural amount "
                          "of content needed for the requested runtime. Do not add arbitrary word, sentence, "
                          "or scene-count limits. Do not shorten the creative work merely to fit a template. "
                          "Output JSON only and finish every required field."
                    )
                    # A free route that has already truncated a large prompt is unlikely to
                    # succeed when the same 20k-token user message is sent again. Keep the compact
                    # request's task identity (subject, format, audience, language and other short
                    # header fields), but omit the long creative body and repeated constraints.
                    header = []
                    header_size = 0
                    for line in user.splitlines():
                        line = line.strip()
                        if not line:
                            continue
                        if len(line) > 180 or header_size + len(line) > 700:
                            break
                        header.append(line)
                        header_size += len(line) + 1
                    recovery_user = "\n".join(header).strip()
                    if not recovery_user:
                        recovery_user = re.sub(r"\\s+", " ", user).split("LONG ORIGINAL PROMPT", 1)[0][:600]
                    recovery_user += (
                        "\n\nCreate the complete requested result using the task details above. "
                        "Return valid JSON matching the schema; do not explain."
                    )
                    recovery_text = p.complete(
                        compact_system, recovery_user, schema=schema if schema is not None else {},
                        max_tokens=min(max_tokens, 2800), temperature=temp
                    )
                    recovered = extract_json(recovery_text)
                    if not isinstance(recovered, dict):
                        raise LLMError(f"{p}: JSON recovery did not return an object")
                    return recovered

                try:
                    text = p.complete(system, user, schema=schema if schema is not None else {},
                                      max_tokens=max_tokens, temperature=temp)
                except LLMError as request_error:
                    # A truncation raises before parsing, so parse-only recovery misses this common failure.
                    if is_free_route and ("truncat" in str(request_error).lower()
                                          or "token limit" in str(request_error).lower()
                                          or "finish_reason=length" in str(request_error).lower()):
                        try:
                            return compact_recovery(request_error)
                        except Exception as recovery_error:
                            # Truncation is deterministic for this prompt/route. Do not repeat the
                            # same original + compact requests; let the outer provider chain advance.
                            raise PermanentError(
                                f"{p}: original response was truncated and compact recovery failed: {recovery_error}"
                            ) from recovery_error
                    raise

                try:
                    return extract_json(text)
                except LLMError as parse_error:
                    if is_free_route:
                        try:
                            return compact_recovery(parse_error)
                        except Exception as recovery_error:
                            # Do not replay a known-bad free route indefinitely; advance to failover.
                            raise PermanentError(
                                f"{p}: invalid JSON and compact recovery failed; "
                                f"initial error: {parse_error}; recovery error: {recovery_error}"
                            ) from recovery_error
                    # Cloudflare models sometimes wrap otherwise-complete JSON in prose or fences.
                    # Retry once with the entire original brief and an explicit JSON-only reminder;
                    # never trim scenes, runtime, or creative instructions.
                    if getattr(p, "preset", None) and p.preset.kind == "cloudflare":
                        retry_system = (
                            system.rstrip()
                            + "\n\nFORMAT CORRECTION: Your previous answer was not valid JSON. "
                              "Regenerate the COMPLETE answer for the original request. Return exactly "
                              "one valid JSON object matching the supplied schema, with every required "
                              "field complete. Do not use Markdown fences or commentary. Do not shorten "
                              "the requested content or omit any sections."
                        )
                        retry_text = p.complete(
                            retry_system, user, schema=schema if schema is not None else {},
                            max_tokens=max_tokens, temperature=temp
                        )
                        try:
                            return extract_json(retry_text)
                        except LLMError as retry_error:
                            raise PermanentError(
                                f"{p}: JSON remained invalid after one full-brief format retry: {retry_error}"
                            ) from retry_error
                    raise
            try:
                # Keep retries short so overloaded endpoints hand off to another provider.
                result = with_retries(_call, attempts=2, base_delay=2, label=f"LLM {p}")
                if p is not self.providers[0]:
                    log.info("Used fallback LLM %s", p)
                return result
            except Exception as e:  # cool transient failures and try the next provider
                _cool_provider(p, e)
                errors.append(f"{p}: {e}")
                log.warning("LLM %s failed: %s", p, e)
        raise LLMError("All LLM providers failed:\n  " + "\n  ".join(errors))
