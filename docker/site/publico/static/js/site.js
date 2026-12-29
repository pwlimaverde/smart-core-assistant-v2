// Navbar scroll effect
window.addEventListener('scroll', () => {
    const navbar = document.getElementById('public-navbar');
    if (window.scrollY > 50) {
        navbar.classList.add('bg-[#1c1917]/90', 'backdrop-blur-md', 'shadow-lg', 'py-2');
        navbar.classList.remove('bg-transparent', 'py-4');
    } else {
        navbar.classList.remove('bg-[#1c1917]/90', 'backdrop-blur-md', 'shadow-lg', 'py-2');
        navbar.classList.add('bg-transparent', 'py-4');
    }
});
