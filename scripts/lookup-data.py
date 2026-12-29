#!/usr/bin/env python3
"""Writes crates/letters-lookup/data/en.lookup, the words Look up knows, from their sources.

    python3 scripts/lookup-data.py <english-wordnet>/src/yaml <cmudict.dict>

The first is the `src/yaml` folder of a release of Open English WordNet
(https://github.com/globalwordnet/english-wordnet, tag `2026-edition`), the second the CMU Pronouncing
Dictionary's `cmudict.dict` (https://github.com/cmusphinx/cmudict). Needs PyYAML. `data/SOURCES.txt` says
what each is and under which terms, and `src/data.rs` reads what this writes. The words of grammar those
leave out ("his", "the", "because") come from `data/en-function.tsv`, written for Letters: a word, its kind,
a hint, what it means and an example, with tabs between.
"""
import glob
import os
import re
import struct
import sys
import zlib
from collections import defaultdict

import yaml

Loader = getattr(yaml, 'CSafeLoader', yaml.SafeLoader)
source, cmu = sys.argv[1], sys.argv[2]
out = os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'crates', 'letters-lookup', 'data', 'en.lookup')

# How many words or meanings share a compressed block. A lookup opens one block of words and one for each
# meaning, so a block is small, and a file of small blocks is a tenth larger than one compressed whole.
BLOCK = 256

# The word shown after a kind of word, as in "(noun, feeling)", by the file a meaning comes from. A file
# that is not named shows its own name, and an empty one nothing.
HINTS = {
    'all': '', 'pert': '', 'ppl': '', 'Tops': '', 'artifact': 'object', 'cognition': 'thought', 'stative': 'state',
    'attribute': 'quality', 'possession': 'owning', 'social': 'society', 'consumption': 'eating', 'object': 'nature',
    'spatial': 'place', 'temporal': 'time', 'speaker_oriented': 'attitude',
}
KINDS = {'noun': 'noun', 'verb': 'verb', 'adj': 'adj', 'adv': 'adv', 'name': 'name'}
# The order of a word's kinds when they have as many meanings each.
ORDER = 'nvasre'


def clean(text):
    return re.sub(r'\s+', ' ', str(text)).replace('|', '/').strip()


def read(pattern):
    found = {}
    for path in sorted(glob.glob(os.path.join(source, pattern))):
        with open(path, encoding='utf-8') as file:
            found[os.path.basename(path)[:-5]] = yaml.load(file, Loader=Loader) or {}
    return found


# Meanings, each with the file it came from.
kinds, kind_of = [], {}
synsets = {}
for name, group in read('[anv]*.*.yaml').items():
    if name.split('.')[0] not in KINDS:
        continue
    first, second = name.split('.', 1)
    kind = (KINDS[first], HINTS.get(second, second.replace('_', ' ')))
    if kind not in kind_of:
        kind_of[kind] = len(kinds)
        kinds.append(kind)
    for key, synset in group.items():
        synset['kind'] = kind_of[kind]
        synsets[key] = synset

# Words, and the word each sense belongs to, for antonyms.
entries = {}
for group in read('entries-*.yaml').values():
    for word, parts in group.items():
        entries.setdefault(str(word), {}).update(parts)

# The words of grammar, which come first where the word is also a noun ("it" before "IT", "can" before a tin).
closed = set()
with open(os.path.join(os.path.dirname(out), 'en-function.tsv'), encoding='utf-8') as file:
    for n, row in enumerate(file):
        word, first, second, definition, example = row.rstrip('\n').split('\t')
        kind = (first, second)
        if kind not in kind_of:
            kind_of[kind] = len(kinds)
            kinds.append(kind)
        key = 'grammar-%04d' % n
        synsets[key] = {'kind': kind_of[kind], 'definition': [definition], 'example': [example], 'members': [word]}
        entries.setdefault(word, {}).setdefault('0', {'sense': []})['sense'].append({'id': key, 'synset': key})
        closed.add(word)

word_of = {sense['id']: word for word, parts in entries.items() for part in parts.values() for sense in part.get('sense', [])}

# ARPAbet to IPA, with the stress mark before the syllable it falls on.
IPA = {'AA': 'ɑ', 'AE': 'æ', 'AH': 'ʌ', 'AO': 'ɔ', 'AW': 'aʊ', 'AY': 'aɪ', 'B': 'b', 'CH': 'tʃ', 'D': 'd', 'DH': 'ð', 'EH': 'ɛ',
       'ER': 'ɝ', 'EY': 'eɪ', 'F': 'f', 'G': 'ɡ', 'HH': 'h', 'IH': 'ɪ', 'IY': 'i', 'JH': 'dʒ', 'K': 'k', 'L': 'l', 'M': 'm',
       'N': 'n', 'NG': 'ŋ', 'OW': 'oʊ', 'OY': 'ɔɪ', 'P': 'p', 'R': 'ɹ', 'S': 's', 'SH': 'ʃ', 'T': 't', 'TH': 'θ', 'UH': 'ʊ',
       'UW': 'u', 'V': 'v', 'W': 'w', 'Y': 'j', 'Z': 'z', 'ZH': 'ʒ'}
ONSETS = set('P B T D K G F V TH DH S Z SH ZH HH M N L R W Y CH JH PL PR BL BR TR DR KL KR GL GR FL FR THR SHR SP ST SK SM SN SL SW '
             'TW DW KW GW SPL SPR STR SKR SKW PY BY KY FY MY HHY VY'.split())


def ipa(phones):
    vowels = [i for i, p in enumerate(phones) if p[-1].isdigit()]
    starts = {}
    for n, v in enumerate(vowels):
        first = vowels[n - 1] + 1 if n else 0
        cut = v
        while cut > first and ''.join(phones[cut - 1:v]) in ONSETS:
            cut -= 1
        starts[first if n == 0 else cut] = phones[v][-1]
    text = ''
    for i, p in enumerate(phones):
        if i in starts and len(vowels) > 1:
            text += {'1': 'ˈ', '2': 'ˌ'}.get(starts[i], '')
        text += 'ə' if p == 'AH0' else 'ɚ' if p == 'ER0' else IPA[p.rstrip('012')]
    return text


spoken = {}
with open(cmu, encoding='latin-1') as file:
    for line in file:
        fields = line.split('#')[0].split()
        if fields and '(' not in fields[0]:
            spoken[fields[0]] = ipa(fields[1:])


def said(part):
    """A part's American and British pronunciations: (us, gb), the second empty where they do not differ."""
    us = gb = ''
    for one in part.get('pronunciation', []):
        value, variety = clean(one.get('value', '')).strip('/[]'), one.get('variety')
        if value and variety == 'GB':
            gb = gb or value
        elif value and variety in (None, 'US'):
            us = us or value
    us = us or gb
    return (us, '' if gb == us else gb) if us else None


order = sorted(synsets)
at = {key: i for i, key in enumerate(order)}
forms = defaultdict(set)
# An empty word among a form's words says its ending is no guide: "his" is not "hi" with an s.
for word in closed:
    forms[word].add('')
lines = []
words = sorted(entries, key=lambda w: (w.lower(), w))
for word in words:
    parts = entries[word]
    keys = sorted(parts, key=lambda k: (k != '0', -len(parts[k].get('sense', [])), ORDER.find(k[0])))
    voices = {key: said(parts[key]) for key in keys}
    heard = {v for v in voices.values() if v}
    if not heard and word.lower() in spoken:
        heard = {(spoken[word.lower()], '')}
    whole = len(heard) == 1
    fields = ['/' + '/'.join(next(iter(heard))).rstrip('/')] if whole else []
    last = None
    for key in keys:
        for form in parts[key].get('form', []):
            if clean(form).lower() != word.lower():
                forms[clean(form)].add(word)
        if not whole and heard and voices[key] != last:
            last = voices[key]
            fields.append('/' + '/'.join(last or ()).rstrip('/'))
        for sense in parts[key].get('sense', []):
            if sense['synset'] not in at:
                continue
            against = [word_of[a] for a in sense.get('antonym', []) if a in word_of]
            fields.append(str(at[sense['synset']]) + ('!' + '|'.join(dict.fromkeys(against)) if against else ''))
    lines.append('\t'.join(fields))

meanings = []
for key in order:
    synset = synsets[key]
    members = [clean(m) for m in synset.get('members', [])]
    near = []
    if synset.get('partOfSpeech') == 's':
        for other in synset.get('similar', []):
            near += [clean(m) for m in synsets.get(other, {}).get('members', [])[:2]]
    example = synset.get('example') or ['']
    example = example[0].get('text', '') if isinstance(example[0], dict) else example[0]
    definition = clean((synset.get('definition') or [''])[0])
    meanings.append('\t'.join([str(synset['kind']), definition, clean(example).strip('"'), '|'.join(members), '|'.join(near[:4])]))


def blocks(rows):
    return ['\n'.join(rows[i:i + BLOCK]) for i in range(0, len(rows), BLOCK)]


chunks = [
    '\n'.join(kind + '\t' + hint for kind, hint in kinds),
    '\n'.join(words),
    '\n'.join(form + '\t' + '|'.join(sorted(to)) for form, to in sorted(forms.items())),
] + blocks(lines) + blocks(meanings)
packed = [zlib.compress(chunk.encode('utf-8'), 9)[2:-4] for chunk in chunks]

head = b'LTLK\x01' + struct.pack('<III', len(words), len(order), len(packed))
ends, total = [], 0
for chunk in packed:
    total += len(chunk)
    ends.append(total)
os.makedirs(os.path.dirname(out), exist_ok=True)
with open(out, 'wb') as file:
    file.write(head + struct.pack('<%dI' % len(ends), *ends) + b''.join(packed))
print(len(words), 'words,', len(order), 'meanings,', len(forms), 'forms,', sum(1 for l in lines if l.startswith('/')), 'said,',
      os.path.getsize(out) // 1024, 'KB')
