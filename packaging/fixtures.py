from pathlib import Path
import fitz, docx, pptx, openpyxl, zipfile
from PIL import Image
from openpyxl.drawing.image import Image as ExcelImage
from pptx.util import Inches
out = Path(__file__).resolve().parents[1] / 'assets' / 'fixtures'
out.mkdir(exist_ok=True)
pic = str(out.parent / "sample.png")
im=Image.open(pic)
sample=out.parent/'sample.pdf'
if not sample.exists():
 with fitz.open() as demo:
  for _ in range(2):
   page=demo.new_page(width=im.width,height=im.height)
   page.insert_image(page.rect,filename=pic)
  demo.save(sample)
im.save(out/'two.tiff',save_all=True,append_images=[im.copy()])
d=docx.Document()
d.add_paragraph('合同条款 A & B')
table=d.add_table(1,2)
table.cell(0,0).text='项目'
table.cell(0,1).text='编号'
d.add_picture(pic)
d.save(out/'合同.docx')
p=pptx.Presentation()
s=p.slides.add_slide(p.slide_layouts[6])
s.shapes.add_textbox(0,0,Inches(4),Inches(1)).text='销售进度'
s.shapes.add_picture(pic,0,Inches(1),Inches(6))
p.save(out/'演示.pptx')
wb=openpyxl.Workbook()
sheet=wb.active
sheet.title='发票'
sheet.append(['编号','金额'])
sheet.append(['00123',12800])
wb.create_sheet('凭证').add_image(ExcelImage(pic))
wb.save(out/'票据.xlsx')
with fitz.open() as pdf:
 a=pdf.new_page()
 a.insert_text((40,60),'DIGITAL-PAGE-12345')
 b=pdf.new_page()
 b.insert_text((50,40),'MIXED-PAGE')
 b.insert_image(fitz.Rect(20,50,570,430),filename=pic)
 pdf.save(out/'mixed.pdf')
with zipfile.ZipFile(out/'bundle.zip','w',zipfile.ZIP_DEFLATED) as z:
 z.writestr('文件甲.txt','来自文件甲')
 z.writestr('文件乙.csv','编号,金额\n00123,12500')
 z.writestr('../outside.exe',b'no')

