#!/usr/bin/env python3
"""Що є в готових бінарниках рушія: binary.py <libkilogram_calls.so> <kilogram-call>.

Перевіряє залежності (жодних ffmpeg, openh264, dav1d, PipeWire, X11, GLib і системного libsrtp, який
в Arch тягне NSS і SQLite), відсутність чужих кодеків серед символів і те, що назовні видно лише
kg_call_*.
"""
import re
import subprocess
import sys

BAD_LIBS = re.compile(
    r'avcodec|avformat|avutil|swscale|swresample|openh264|x264|x265|dav1d|aom|SvtAv1'
    r'|pipewire|pulse|asound|libX|xcb|glib|gobject|gio'
    r'|srtp|libnss|libnspr|libplds|libplc|softokn|freebl|sqlite'
)
# Реалізації кодеків. Розбір RTP і SPS/PPS H.264 (rtp_format_h264 тощо) у WebRTC лишається: він не
# декодує й працює лише для узгодженого кодека, а ми пропонуємо тільки VP8.
BAD_SYMBOLS = re.compile(
    r'H264(Encoder|Decoder)Impl|H265(Encoder|Decoder)|WelsCreate|avcodec_|LibvpxVp9|Vp9FrameBuffer'
    r'|Dav1d|dav1d_|aom_codec|vpx_codec_vp9|AudioDecoderL16|AudioEncoderL16|DesktopCapture'
)


def run(*args: str) -> str:
    return subprocess.run(args, check=True, capture_output=True, text=True).stdout


def main() -> int:
    library, host = sys.argv[1:]
    failures = []
    for path in (library, host):
        libs = run('ldd', path)
        print(libs, end='')
        failures += [f'{path}: зайва бібліотека: {line.strip()}' for line in libs.splitlines() if BAD_LIBS.search(line)]
        if 'not found' in libs:
            failures.append(f'{path}: бракує бібліотеки')

    symbols = run('nm', '-C', library).splitlines()
    print(f'символів у бібліотеці: {len(symbols)}')
    if not any('LibvpxVp8Decoder' in line for line in symbols):
        failures.append('немає VP8: перевірка символів нічого не доводить')
    failures += [f'чужий кодек: {line}' for line in symbols if BAD_SYMBOLS.search(line)]

    exported = [line.split()[-1] for line in run('nm', '-D', '--defined-only', library).splitlines()]
    print('назовні:', ' '.join(sorted(exported)))
    failures += [f'зайвий символ назовні: {name}' for name in exported if not name.startswith('kg_call_')]

    # Збірка для розбору несправностей (KG_CALL_DEV) лишає рушієві stderr.
    with open(host, 'rb') as binary:
        if b'KG_DEV_' in binary.read():
            failures.append(f'{host}: збірка з KG_CALL_DEV, у пакет її не можна')

    for failure in failures[:40]:
        print('FAIL:', failure, file=sys.stderr)
    return 1 if failures else 0


if __name__ == '__main__':
    sys.exit(main())
