# Вбудовані шрифти

Дизайн обирає лише з цих родин (інваріант 14), система нічого не підставляє. Файли — байт у байт з першоджерела, без підрізання; звірка — `sha256sum -c SHA256SUMS`. Ліцензія всіх — SIL Open Font License 1.1, текст поруч: `<родина>.OFL.txt`; у пакет вона йде разом зі шрифтом.

| Файл | Версія | Звідки |
|---|---|---|
| `OpenSans.ttf`, `OpenSans-Italic.ttf` | 3.003 | [google/fonts](https://github.com/google/fonts) `1c627bfa375fc51cf86fabeca4f6e08a95f0aa5c`, `ofl/opensans/` |
| `Roboto.ttf` | 3.015 | там само, `ofl/roboto/` |
| `Vazirmatn.ttf` | 33.003 | [rastikerdar/vazirmatn](https://github.com/rastikerdar/vazirmatn) `83629f877e8f084cc07b47030b5d3a0ff06c76ec`, `fonts/variable/` |
| `Inter.ttf` | 4.1 | [rsms/inter](https://github.com/rsms/inter) `e3a3d4c57d5ecc01453a575621882a384c1995a3`, `docs/font-files/InterVariable.ttf` |
| `NotoSansMono.ttf` | 2.014 | [notofonts/latin-greek-cyrillic](https://github.com/notofonts/latin-greek-cyrillic/releases/tag/NotoSansMono-v2.014), `unhinted/slim-variable-ttf/` |
| `NotoColorEmoji.ttf` | 2.057, COLRv1 | [googlefonts/noto-emoji](https://github.com/googlefonts/noto-emoji) `v2026-09-24-unicode18_0`, `2D/fonts/Noto-COLRv1.ttf` |

- Знака `₴` немає в Open Sans і Roboto, перської — ніде, крім Vazirmatn; порядок запасних родин — `Look.fallback` у `app/lib/src/design/look.dart`. Емодзі — останні й під своєю назвою: у цьому шрифті є цифри й пробіл.
- Windows: чи малює Flutter там COLRv1, перевірити у фазі 5; запасний варіант — `NotoColorEmoji.ttf` (CBDT) тієї ж версії, 10,7 МБ.
