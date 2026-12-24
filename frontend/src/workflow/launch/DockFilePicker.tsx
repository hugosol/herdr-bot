import { useEffect, useState } from 'react'
import { fetchDirectory, type BrowseResult, type DirectoryListing } from '../../controllers/dockBrowserController'
import type { DockRegistration } from '../../controllers/dockController'

type Props = {
  id: string
  docks: DockRegistration[]
  dockId: string
  relative: boolean
  onSelect: (path: string) => void
}

export function dockFilePath(root: string, path: string) {
  const separator = root.includes('\\') ? '\\' : '/'
  return root.replace(/[\\/]$/, '') + separator + path.replaceAll('/', separator)
}

export function DockFilePicker({ id, docks, dockId, relative, onSelect }: Props) {
  const [selected, setSelected] = useState(dockId)
  const [folder, setFolder] = useState<string | null>(null)
  const root = docks.find(dock => dock.id === selected)?.path

  if (folder === null) return <button type="button" disabled={relative ? !root : !docks.length} onClick={() => setFolder('')} aria-label={`选择文件 ${id}`}>选择文件{relative && ` ${id}`}</button>
  return <div role="group" aria-label={`选择文件 ${id}`}>
    {!relative && <label>浏览 Dock<select value={selected} onChange={event => { setSelected(event.target.value); setFolder('') }}>
      <option value="">请选择已登记 Dock</option>
      {docks.map(dock => <option key={dock.id} value={dock.id}>{dock.id} · {dock.path}</option>)}
    </select></label>}
    <button type="button" onClick={() => setFolder(null)}>取消选择</button>
    {folder && <button type="button" onClick={() => setFolder(folder.substring(0, folder.lastIndexOf('/')))}>上级目录</button>}
    {root && <>
      <p>{root} / {folder}</p>
      <Directory key={`${root}\n${folder}`} root={root} folder={folder} onOpen={setFolder} onSelect={path => {
        onSelect(relative ? path : dockFilePath(root, path))
        setFolder(null)
      }} />
    </>}
  </div>
}

function Directory({ root, folder, onOpen, onSelect }: {
  root: string; folder: string; onOpen: (folder: string) => void; onSelect: (path: string) => void
}) {
  const [listing, setListing] = useState<BrowseResult<DirectoryListing>>()
  useEffect(() => {
    void fetchDirectory(root, folder).then(setListing)
  }, [folder, root])

  if (!listing) return <p role="status">正在读取目录……</p>
  if (listing.kind !== 'ok') return <p role="alert">{listing.kind === 'rejected' ? listing.message : '无法读取目录。'}</p>
  if (!listing.value.entries.length) return <p>空目录</p>
  return <ul>{listing.value.entries.map(entry => <li key={entry.path}>
    <button type="button" disabled={entry.kind === 'link'} title={entry.linkReason}
      onClick={() => entry.kind === 'directory' ? onOpen(entry.path) : onSelect(entry.path)}>
      {entry.name}{entry.kind === 'directory' && '/'}
    </button>
  </li>)}</ul>
}
