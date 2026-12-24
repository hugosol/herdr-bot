import Markdown from 'react-markdown'

/** React text nodes and the renderer's URL policy keep Map-authored Markdown inert. */
export function MapInputRequirements({ content }: { content: string }) {
  return <section aria-label="Map 说明" className="scheduler-details">
    <h3>Map 说明</h3>
    <div className="scheduler-input-markdown"><Markdown skipHtml>{content}</Markdown></div>
  </section>
}
