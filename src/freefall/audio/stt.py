"""Pluggable speech-to-text. Specs:

  openai:<model>             OpenAI /v1/audio/transcriptions (e.g. gpt-4o-mini-transcribe)
  openai-compatible:<model>  Any OpenAI-compatible /audio/transcriptions endpoint
  groq:<model>               Groq / OpenAI-compatible transcription endpoint via base_urls
  gemini:<model>             Google Gemini generateContent with inline WAV audio
  deepseek:<model>           DeepSeek /v1/tools/asr (e.g. deepseek:asr)
  fake:<text>                returns fixed text (tests)
"""
from __future__ import annotations

import base64
import io
import time
import wave
from typing import Protocol

import httpx

from ..config import Config, _is_loopback, split_spec
from urllib.parse import urlsplit
from ..providers._http import _safe_error_text, client


class STT(Protocol):
    name: str

    async def transcribe(self, pcm: bytes, rate: int) -> str: ...


def pcm_to_wav(pcm: bytes, rate: int) -> bytes:
    buf = io.BytesIO()
    with wave.open(buf, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(rate)
        w.writeframes(pcm)
    return buf.getvalue()


class OpenAITranscription:
    def __init__(self, model: str, api_key: str | None, base_url: str, vendor: str = "openai"):
        self.model = model
        self.name = f"{vendor}:{model}"
        self._key = api_key
        self.base_url = base_url
        self.last_ms = 0.0

    async def transcribe(self, pcm: bytes, rate: int) -> str:
        allow_no_key = (
            self.name.startswith("openai-compatible:")
            and _is_loopback(urlsplit(self.base_url).hostname)
        )
        if not self._key and not allow_no_key:
            raise RuntimeError(f"no API key for STT {self.name}")
        headers = {"authorization": f"Bearer {self._key}"} if self._key else {}
        t0 = time.perf_counter()
        resp = await client(self.base_url).post(
            f"{self.base_url}/audio/transcriptions",
            headers=headers,
            data={"model": self.model, "response_format": "json"},
            files={"file": ("audio.wav", pcm_to_wav(pcm, rate), "audio/wav")},
            timeout=httpx.Timeout(30.0),
        )
        self.last_ms = (time.perf_counter() - t0) * 1000
        if resp.status_code >= 400:
            raise RuntimeError(
                f"STT HTTP {resp.status_code}: {_safe_error_text(resp.content, 200)}"
            )
        return (resp.json().get("text") or "").strip()


class GeminiTranscription:
    _PROMPT = (
        "Transcribe this audio verbatim. Return only the spoken words, "
        "or an empty string if there is no speech."
    )

    def __init__(self, model: str, api_key: str | None, base_url: str):
        self.model = (model or "gemini-3.5-flash-lite").removeprefix("models/")
        self.name = f"gemini:{self.model}"
        self._key = api_key
        self.base_url = base_url
        self.last_ms = 0.0

    async def transcribe(self, pcm: bytes, rate: int) -> str:
        if not self._key:
            raise RuntimeError(f"no API key for STT {self.name}")
        audio_b64 = base64.b64encode(pcm_to_wav(pcm, rate)).decode("ascii")
        payload = {
            "contents": [
                {
                    "role": "user",
                    "parts": [
                        {"inline_data": {"mime_type": "audio/wav", "data": audio_b64}},
                        {"text": self._PROMPT},
                    ],
                }
            ],
            "generationConfig": {"temperature": 0.0, "maxOutputTokens": 256},
        }
        t0 = time.perf_counter()
        resp = await client(self.base_url).post(
            f"{self.base_url}/models/{self.model}:generateContent",
            headers={"x-goog-api-key": self._key, "content-type": "application/json"},
            json=payload,
            timeout=httpx.Timeout(30.0),
        )
        self.last_ms = (time.perf_counter() - t0) * 1000
        if resp.status_code >= 400:
            raise RuntimeError(f"STT HTTP {resp.status_code}: {_safe_error_text(resp.content, 200)}")
        parts = [
            part.get("text", "")
            for cand in resp.json().get("candidates", [])
            for part in cand.get("content", {}).get("parts", [])
            if part.get("text") and not part.get("thought")
        ]
        return "".join(parts).strip()


class DeepSeekTranscription:
    """DeepSeek ASR tool endpoint: POST <base_url>/tools/asr (multipart WAV)."""

    def __init__(self, model: str, api_key: str | None, base_url: str):
        self.model = model or "asr"
        self.name = f"deepseek:{self.model}"
        self._key = api_key
        self.base_url = base_url.rstrip("/")
        self.last_ms = 0.0

    async def transcribe(self, pcm: bytes, rate: int) -> str:
        allow_no_key = _is_loopback(urlsplit(self.base_url).hostname)
        if not self._key and not allow_no_key:
            raise RuntimeError(f"no API key for STT {self.name}")
        headers = {"authorization": f"Bearer {self._key}"} if self._key else {}
        t0 = time.perf_counter()
        resp = await client(self.base_url).post(
            f"{self.base_url}/tools/asr",
            headers=headers,
            files={"file": ("audio.wav", pcm_to_wav(pcm, rate), "audio/wav")},
            timeout=httpx.Timeout(30.0),
        )
        self.last_ms = (time.perf_counter() - t0) * 1000
        if resp.status_code >= 400:
            raise RuntimeError(
                f"STT HTTP {resp.status_code}: {_safe_error_text(resp.content, 200)}"
            )
        return (resp.json().get("text") or "").strip()


class FakeSTT:
    def __init__(self, text: str = ""):
        self.text = text
        self.name = "fake"
        self.calls = 0

    async def transcribe(self, pcm: bytes, rate: int) -> str:
        self.calls += 1
        # Partial transcripts grow with audio length, like a real recognizer.
        words = self.text.split()
        secs = len(pcm) / 2 / rate
        n = max(1, min(len(words), int(secs * 3)))
        return " ".join(words[:n])


def make_stt(spec: str, config: Config) -> STT:
    vendor, model = split_spec(spec)
    if vendor == "fake":
        return FakeSTT(model)
    if vendor in {"openai", "groq", "openai-compatible"}:
        return OpenAITranscription(
            model, config.stt_api_key(vendor), config.stt_url(vendor), vendor
        )
    if vendor == "gemini":
        return GeminiTranscription(
            model, config.stt_api_key("gemini"), config.stt_url("gemini")
        )
    if vendor == "deepseek":
        return DeepSeekTranscription(
            model, config.stt_api_key("deepseek"), config.stt_url("deepseek")
        )
    raise ValueError(f"unknown STT {spec!r}")
