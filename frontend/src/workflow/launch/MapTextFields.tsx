import type { MapFileInput } from '../../controllers/schedulerController'
import type { MapTextInputs } from '../../controllers/workflowController'

type Props = {
  inputs: Pick<MapFileInput, 'id' | 'description' | 'required'>[]
  values?: MapTextInputs
  onChange: (values: MapTextInputs) => void
  disabled: boolean
  prefix: string
}

export function MapTextFields({ inputs, values, onChange, disabled, prefix }: Props) {
  function omit(id: string) {
    const next = { ...values }
    delete next[id]
    onChange(next)
  }

  return inputs.map(({ id, description, required }) => {
    const text = values && Object.hasOwn(values, id) ? values[id] : undefined
    return <div key={id}>
      <label>文本输入 {id}（{required ? '必需' : '可选'}）{description && ` · ${description}`}
        <textarea id={`${prefix}-text-input-${id}`} className="dock-form__input" rows={3} disabled={disabled}
          value={text ?? ''} placeholder={text === undefined ? '未提供' : '将提供空文本'}
          onChange={event => onChange({ ...values, [id]: event.target.value })} />
      </label>
      {text === undefined
        ? <button type="button" disabled={disabled} onClick={() => onChange({ ...values, [id]: '' })}>提供空文本 {id}</button>
        : <button type="button" disabled={disabled} onClick={() => omit(id)}>不提供 {id}</button>}
    </div>
  })
}
