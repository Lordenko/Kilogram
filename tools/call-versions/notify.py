#!/usr/bin/env python3
"""Шле текст зі stdin у технічний чат через Bot API (`AUDIT.md` D8).

    KILOGRAM_BOT_TOKEN=… KILOGRAM_TECH_CHAT_ID=… python3 tools/call-versions/notify.py < звіт

Токен — частина URL, тож тексти помилок і traceback назовні не виходять: у них буває URL.
"""
import json
import os
import sys
import urllib.error
import urllib.request

API = 'https://api.telegram.org'
# Межа Bot API на текст повідомлення; важливе у звіті — зверху, тож обрізається кінець.
LIMIT = 4096


def send(text, token, chat):
    """`None` — надіслано, інакше — причина без URL."""
    try:
        request = urllib.request.Request(
            f'{API}/bot{token}/sendMessage', headers={'Content-Type': 'application/json'},
            data=json.dumps({'chat_id': chat, 'text': text[:LIMIT]}).encode())
        with urllib.request.urlopen(request, timeout=30) as response:
            answer = json.loads(response.read(1 << 20))
        return None if answer.get('ok') is True else 'сервер відповів не ok'
    except urllib.error.HTTPError as error:
        error.close()
        return f'HTTP {error.code}'
    except Exception as error:
        return type(error).__name__


def main():
    token = os.environ.get('KILOGRAM_BOT_TOKEN')
    chat = os.environ.get('KILOGRAM_TECH_CHAT_ID')
    if not token or not chat:
        print('немає KILOGRAM_BOT_TOKEN чи KILOGRAM_TECH_CHAT_ID', file=sys.stderr)
        return 1
    text = sys.stdin.read().strip()
    if not text:
        print('нема чого слати', file=sys.stderr)
        return 1
    if reason := send(text, token, chat):
        print(f'не надіслано: {reason}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    sys.exit(main())
