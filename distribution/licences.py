# Rassemble les licences des bibliothèques incluses : licences.py <fichier> <cible>...
import json,subprocess,glob,os,sys
want=set()
for cible in sys.argv[2:]:
    tree=subprocess.run(['cargo','tree','--locked','--target',cible,'-e','normal','--prefix','none','-f','{p}'],capture_output=True,text=True,encoding='utf-8',check=True).stdout
    want|={tuple(l.replace(' (*)','').split()[:2]) for l in tree.splitlines() if l.strip()}
meta=json.loads(subprocess.run(['cargo','metadata','--locked','--format-version','1'],capture_output=True,text=True,encoding='utf-8').stdout)
textes={}; sans=[]; n=0
for p in meta['packages']:
    if (p['name'],'v'+p['version']) not in want or p['name']=='convertmp4': continue
    n+=1; d=os.path.dirname(p['manifest_path']); f=[x for pat in('LICEN[SC]E*','COPYING*','NOTICE*','UNLICENSE*','license*','fonts/*.txt','fonts/*LICENSE*','fonts/OFL*','fonts/UFL*') for x in glob.glob(os.path.join(d,pat)) if os.path.isfile(x)]
    f=sorted({os.path.normcase(x):x for x in f}.values()); nom=f"{p['name']} {p['version']}"
    if not f: sans.append((nom,p['license'],p.get('repository') or ''))
    for x in f:
        t=open(x,encoding='utf-8',errors='replace').read().replace('\r\n','\n').strip(); textes.setdefault(t,set()).add(nom)
o=["Bibliothèques incluses dans ConvertMP4, avec leurs licences.","ConvertMP4 lui-même est sous licence MIT (voir LICENSE).",""]
if sans:
    o+=["Bibliothèques dont le paquet ne contient pas de texte de licence. Elles sont","utilisées sous Apache-2.0 (ou BSL-1.0), dont le texte figure plus bas :"]+[f"  {a} : {b} ({c})" for a,b,c in sans]+[""]
for t,s in sorted(textes.items(),key=lambda e:-len(e[1])): o+=["="*78,", ".join(sorted(s)),"="*78,"",t,""]
open(sys.argv[1],'w',encoding='utf-8',newline='').write("\n".join(o)); print(n,'bibliothèques,',len(textes),'textes ; sans texte :',[a+' '+b for a,b,_ in sans])
