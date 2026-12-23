"""Тести без мережі; уривки — зі справжніх файлів upstream (22/12/2026)."""
import copy
import json
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from unittest import mock

import check
import notify

# tgcalls/v2/InstanceV2ReferenceImpl.cpp
REFERENCE = '''
        _useMtProto = getCustomParameterBool(_customParameters, "network_use_mtproto");
std::vector<std::string> InstanceV2ReferenceImpl::GetVersions() {
    std::vector<std::string> result;
    result.push_back("10.0.0");
    result.push_back("11.0.0");
    return result;
}

int InstanceV2ReferenceImpl::GetConnectionMaxLayer() {
    return 92;
}
'''
# tgcalls/v2/InstanceV2Impl.cpp і v2/SignalingSctpConnection.cpp
IMPL = '''
std::vector<std::string> InstanceV2Impl::GetVersions() {
    std::vector<std::string> result;
    result.push_back("7.0.0");
    // result.push_back("99.0.0");
    result.push_back("13.0.0");
    return result;
}

int InstanceV2Impl::GetConnectionMaxLayer() {
    return 92;
}
    applySignalingSctpTimerOverride(customParameters, "network_sctp_t1_init_ms", options.t1InitTimeoutMs);
'''
# calls_call.cpp (Desktop) і OngoingCallThreadLocalContext.mm (iOS)
DESKTOP = '''
class InstanceV2Impl;
const auto RegisterV2 = tgcalls::Register<tgcalls::InstanceV2Impl>();
const auto RegV2Ref = tgcalls::Register<tgcalls::InstanceV2ReferenceImpl>();
// tgcalls::Register<tgcalls::InstanceV2CompatImpl>();
'''
ANDROID = '''
const auto RegisterTagV2_4_0_1 = Register<InstanceV2Impl>();
const auto RegisterTagV2_4_1_2 = Register<InstanceV2ReferenceImpl>();
'''
IOS = '''
    dispatch_once(&onceToken, ^{
        tgcalls::Register<tgcalls::InstanceV2Impl>();
        /* 18.0.0 (native core) */
        tgcalls::Register<tgcalls::InstanceV2ReferenceImpl>();
    });
'''
SHA = 'a' * 40
OURS = ['11.0.0', '13.0.0', '7.0.0']
PINS = {name: {'url': f'https://github.com/x/{name}', 'branch': 'main', 'commit': SHA}
        for name in ('tgcalls', 'tg_owt', 'libsrtp', 'libyuv')}


def fake_network(changed=()):
    """Відповіді за уривком URL; `changed` — що в цьому тесті інакше."""
    sub = json.dumps({'type': 'submodule', 'sha': SHA, 'submodule_git_url': '../tgcalls.git'})
    answers = {
        '/commits/': SHA,
        '/git/trees/': json.dumps({'tree': [{'path': 'tgcalls/v2/InstanceV2Impl.cpp'},
                                            {'path': 'tgcalls/v2/InstanceV2ReferenceImpl.cpp'},
                                            {'path': 'tgcalls/v2/SignalingSctpOptionsTest.cpp'},
                                            {'path': 'tgcalls/group/GroupInstanceImpl.h'}]}),
        '/contents/': sub,
        'InstanceV2Impl.cpp': IMPL,
        'InstanceV2ReferenceImpl.cpp': REFERENCE,
        'org_telegram_messenger_voip_Instance.cpp': ANDROID,
        'calls_call.cpp': DESKTOP,
        'OngoingCallThreadLocalContext.mm': IOS,
        'security-advisories': json.dumps([{
            'ghsa_id': 'GHSA-6m4c-fvfp-623v', 'severity': 'medium', 'withdrawn_at': None,
            'vulnerabilities': [{'vulnerable_version_range': '= 2.8.0', 'patched_versions': '>= 2.8.3'}]}]),
        check.OSV_CANARY: json.dumps({'vulns': [{'id': 'OSV-2021-1224'}]}),
        'osv.dev': '{}',
    }
    answers.update(changed)

    def fetch(url, data=None, accept=None):
        asked = url + (data or b'').decode()
        for part, answer in answers.items():
            if part in asked:
                return answer
        raise check.Broken(f'{url}: HTTP Error 404: Not Found')

    return mock.patch.object(check, 'fetch', fetch)


def state(changed=()):
    with fake_network(changed):
        return check.snapshot(PINS)


class Parsing(unittest.TestCase):
    def test_engines(self):
        self.assertEqual(check.engines(IMPL), {'InstanceV2Impl': {'versions': ['7.0.0', '13.0.0'], 'max_layer': 92}})

    def test_registrations_skip_comments_and_declarations(self):
        self.assertEqual(check.registrations(DESKTOP, 'd'), ['InstanceV2Impl', 'InstanceV2ReferenceImpl'])
        self.assertEqual(check.registrations(ANDROID, 'a'), ['InstanceV2Impl', 'InstanceV2ReferenceImpl'])

    def test_parameters_include_indirect_reads(self):
        self.assertEqual(check.parameters(IMPL + REFERENCE), {'network_sctp_t1_init_ms', 'network_use_mtproto'})

    def test_our_versions(self):
        lib = 'pub const VERSIONS: [&str; 2] = [\n    "11.0.0", "7.0.0",\n];\n'
        self.assertEqual(check.our_versions(lib), ['11.0.0', '7.0.0'])
        self.assertTrue(check.our_versions((check.ROOT / 'crates/kg-calls/src/lib.rs').read_text()))

    def test_empty_result_is_a_failure(self):
        for broken in (lambda: check.our_versions(''),
                       lambda: check.registrations('int main() {}', 'x'),
                       lambda: check.engines('std::vector<std::string> A::GetVersions() {\n    return kAll;\n}\n'),
                       lambda: check.engines(IMPL.replace('GetConnectionMaxLayer', 'MaxLayer'))):
            self.assertRaises(check.Broken, broken)


class Snapshot(unittest.TestCase):
    def test_reads_every_source(self):
        now = state()
        self.assertEqual(now['clients']['iOS']['versions'], ['7.0.0', '10.0.0', '11.0.0', '13.0.0'])
        self.assertEqual(now['desktop_tgcalls'], SHA)
        self.assertEqual(now['affected'], [])
        self.assertIn('GHSA-6m4c-fvfp-623v', now['advisories'])

    def test_moved_or_silent_source_is_a_failure(self):
        for changed in ({'calls_call.cpp': ''},
                        {'calls_call.cpp': 'Register<InstanceV3Impl>();'},
                        {'InstanceV2Impl.cpp': ''},
                        {'security-advisories': '[]'},
                        {'/contents/': '{"type": "dir"}'},
                        {'/commits/': '{"message": "Not Found"}'},
                        {check.OSV_CANARY: '{}'}):
            self.assertRaises(check.Broken, state, changed)

    def test_osv_hit_for_our_commit(self):
        now = state({'osv.dev': '{"vulns": [{"id": "OSV-1"}]}'})
        self.assertEqual(now['affected'], [f'libsrtp {SHA[:10]}: OSV-1', f'libyuv {SHA[:10]}: OSV-1'])


class Report(unittest.TestCase):
    def setUp(self):
        self.known = state()
        self.now = copy.deepcopy(self.known)

    def report(self):
        return check.report(self.now, self.known, ['11.0.0', '13.0.0', '7.0.0'], PINS)

    def test_nothing_changed(self):
        self.assertEqual(self.report(), ([], []))
        self.assertEqual(check.render([], []), 'Дзвінки: без змін.')

    def test_lost_version_repeats_even_when_known(self):
        self.now['clients']['iOS']['versions'] = ['7.0.0', '13.0.0']
        self.known = copy.deepcopy(self.now)
        self.assertEqual(self.report(), (['iOS: немає наших версій 11.0.0'], []))
        self.now['clients']['iOS']['versions'] = ['20.0.0']
        self.assertIn('iOS: жодної з наших версій — дзвінки з ним не підуть', self.report()[0])

    def test_new_higher_version(self):
        self.now['engines']['InstanceV2Impl']['versions'].append('20.0.0')
        important, other = self.report()
        self.assertEqual(important, ['нова версія 20.0.0, вища за наш максимум 13.0.0 (tgcalls)'])
        self.assertEqual(len(other), 1)

    def test_advisories_and_parameters(self):
        self.now['advisories']['GHSA-new'] = 'libsrtp, high'
        self.now['affected'] = ['libsrtp abc: OSV-1']
        self.now['parameters'].append('network_new_wire')
        important, _ = self.report()
        for part in ('advisory для нашого commit', 'GHSA-new', 'network_new_wire'):
            self.assertTrue(any(part in line for line in important), part)

    def test_upstream_moved(self):
        self.now['heads']['tg_owt'] = 'b' * 40
        self.now['desktop_tgcalls'] = 'c' * 40
        important, other = self.report()
        self.assertEqual(important, [])
        self.assertEqual(len(other), 2)

    def test_no_difference_is_lost(self):
        self.now['affected'], self.known['affected'] = [], ['libsrtp abc: OSV-1']
        self.assertEqual(self.report(), ([], ['знімок відрізняється від known.json: affected']))


class Bot(unittest.TestCase):
    TOKEN = '123:secret-token'

    def serve(self, status):
        received = []

        class Handler(BaseHTTPRequestHandler):
            def do_POST(handler):
                body = handler.rfile.read(int(handler.headers['Content-Length']))
                received.append((handler.path, json.loads(body)))
                handler.send_response(status)
                handler.end_headers()
                handler.wfile.write(b'{"ok": true}')

            def log_message(handler, *args):
                pass

        server = HTTPServer(('127.0.0.1', 0), Handler)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        return f'http://127.0.0.1:{server.server_port}', received

    def test_sends_truncated_plain_text(self):
        url, received = self.serve(200)
        with mock.patch.object(notify, 'API', url):
            self.assertIsNone(notify.send('я' * 5000, self.TOKEN, '-100'))
        self.assertEqual(received, [(f'/bot{self.TOKEN}/sendMessage', {'chat_id': '-100', 'text': 'я' * 4096})])

    def test_failure_never_names_the_url(self):
        url, _ = self.serve(401)
        # Відмова сервера, непридатна адреса й токен із переведенням рядка: у тексті помилки
        # `http.client` для останніх двох є весь шлях.
        for api, token in ((url, self.TOKEN), ('nowhere', self.TOKEN), (url, self.TOKEN + '\n x')):
            with mock.patch.object(notify, 'API', api):
                reason = notify.send('звіт', token, '1')
            self.assertTrue(reason)
            self.assertNotIn('secret', reason)


if __name__ == '__main__':
    unittest.main()
