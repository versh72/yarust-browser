import { pathToFileURL } from 'node:url'

const repo = 'versh72/yarust-browser'
const folder = 'manifests/y/Yandex/Browser'
const baseline = '26.11.3.960'

function compare(a, b) {
  const x = a.split('.').map(Number), y = b.split('.').map(Number)
  for (let i = 0; i < 4; i++) if (x[i] !== y[i]) return x[i] - y[i]
  return 0
}

export function latest(entries) {
  if (entries.length >= 1000) throw Error('GitHub contents listing may be truncated')
  const versions = entries.filter(e => e.type === 'dir' && /^\d{1,8}(\.\d{1,8}){3}$/.test(e.name))
    .map(e => e.name).sort(compare)
  if (!versions.length) throw Error('No matching WinGet manifests')
  return versions.at(-1)
}

export async function track(request, write = false) {
  const version = latest(await request('microsoft/winget-pkgs/contents/' + folder))
  console.log('WinGet Yandex.Browser', version)
  if (!write || compare(version, baseline) <= 0) return
  const title = 'Проверить совместимость с Яндекс Браузером ' + version
  const issues = repo + '/issues'
  for (let page = 1; ; page++) {
    const list = await request(issues + '?state=all&per_page=100&page=' + page)
    if (list.some(i => !i.pull_request && i.title === title)) return
    if (list.length < 100) break
  }
  await request(issues, {
    title,
    body: 'В [каталоге WinGet](https://github.com/microsoft/winget-pkgs/tree/master/' + folder + '/' + version +
      ') появилась версия ' + version + '.\n\n- [ ] Сверить запуск, ресурсы и снимок V8 на Windows x64.\n- [ ] Перенести изменённые функции и добавить проверки.\n- [ ] Сравнить поведение и расход памяти с оригиналом.\n\nВыпуск YaRust остаётся без изменений.'
  })
}

async function github(path, body) {
  const headers = { Accept: 'application/vnd.github+json' }
  if (process.env.GITHUB_TOKEN) headers.Authorization = 'Bearer ' + process.env.GITHUB_TOKEN
  const response = await fetch('https://api.github.com/repos/' + path, {
    headers, method: body ? 'POST' : 'GET', body: JSON.stringify(body),
    signal: AbortSignal.timeout(30000), redirect: 'error'
  })
  if (!response.ok) throw Error('GitHub API status ' + response.status)
  return response.json()
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const write = process.argv[2] === '--create-issue'
  if (write && process.env.GITHUB_REPOSITORY !== repo) throw Error('Unexpected repository')
  await track(github, write)
}
