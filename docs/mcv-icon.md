# MCV 网站图标

参考《红色警戒 2》苏军移动基地车，以代码重新逐像素绘制：
采用夸张化的红色大驾驶舱、高耸折叠基地舱、黄色折叠吊臂和厚重履带。
以实际标签页的 16×16 像素为设计基准，使用 8 种颜色和大色块；
去掉轮毂、铆钉、细管线、小灯等细节，车身轮廓占满画布宽高，
仅在轮廓外保留透明区域。SVG 与 ICO 使用同一简化造型，避免浏览器
优先选中 SVG 后又显示旧的高细节版本。
不直接裁切或打包游戏截图，不使用阵营徽标或文字。

## 图片参考

通过 Browse MCP 在用户真实 Chrome 的任务专用后台标签页中检索、
查看 Google 图片预览；没有读取登录凭证，也没有保存、分享或发布内容。

- [苏军与盟军 MCV 游戏内多朝向图片 — Command and Conquer Wiki](https://cnc-central.fandom.com/wiki/Mobile_construction_vehicle_(Red_Alert_2))：
  参考苏军红色顶盖、灰色车身、履带与盟军蓝色轮式底盘的区别。
- [MCV 单位图与概念草图 — C&C Wiki](https://cnc.fandom.com/wiki/Mobile_construction_vehicle_(Red_Alert_2))：
  在搜索结果中查看，参考厚重工程车辆而非战斗坦克的轮廓。
- [Soviet M.C.V. — CnC: Condition Red / ModDB](https://www.moddb.com/mods/cnc-condition-red/images/soviet-mcv2)：
  查看放大的图片预览，参考折叠模块、外露管线与前后两段履带。
  这是社区模组重制设计，不是原版游戏素材。

以上图片版权属于各自权利人，仅用作视觉参考；本图标不是官方素材，
不暗示与游戏或其权利人存在合作关系。

## 交付文件

- `frontend/public/favicon.svg`：16×16 像素网格，透明背景，纯色像素路径。
- `frontend/public/favicon.ico`：内含 16、32、48px 三种尺寸，均由同一 16px 原稿最近邻缩放。

`frontend/index.html` 已引用 SVG 与 ICO，并带 `?v=mcv-2` 更新标记以刷新旧图标缓存。
Vite 构建时将 public 文件复制到
静态产物；不需要修改应用组件，也没有执行生产部署。

## 重新生成

当前 Pi 会话没有可用的图像生成模型，本图标由 Python/Pillow 程序绘制，
不是图像模型输出。生成不需要网络；Pillow 仅为美术重建依赖，不参与网站运行。

```sh
# 需要 Python 3 和 Pillow；本次使用已有 Pillow 12.3.0
python scripts/generate-mcv-icon.py
```

保持最近邻缩放和透明背景，不对小尺寸图标施加平滑或模糊。
