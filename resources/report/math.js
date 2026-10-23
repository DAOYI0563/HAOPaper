document.addEventListener('DOMContentLoaded',()=>{
  for(const element of document.querySelectorAll('.math')){
    if(window.katex){try{window.katex.render(element.textContent,element,{displayMode:element.classList.contains('display'),throwOnError:false,trust:false,strict:'warn'});}catch{}}
  }
  for(const link of document.querySelectorAll('a[href^="https://"],a[href^="http://"]')){link.setAttribute('rel','noopener noreferrer');link.title='外部来源，访问需要联网';}
});
